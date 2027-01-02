use flash_render::scene::parse;
use std::panic::{catch_unwind, AssertUnwindSafe};

const FIXTURES: &[&str] = &[
    include_str!("../fixtures/scene/v1/positive/rect-legacy.json"),
    include_str!("../fixtures/scene/v1/positive/all-node-kinds.json"),
    include_str!("../fixtures/scene/v1/positive/numeric-boundaries.json"),
    include_str!("../fixtures/scene/v1/positive/group-depth-boundary.json"),
];
const CASES_PER_FIXTURE: usize = 96;
const CORPUS_SEED: u64 = 0x5343_454e_455f_7631;
const FNV_OFFSET: u64 = 0xcbf29ce484222325;
const FNV_PRIME: u64 = 0x100000001b3;

fn next64(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

fn fnv_bytes(mut hash: u64, bytes: &[u8]) -> u64 {
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

fn mutate_ascii(input: &str, fixture_index: usize, case_index: usize) -> String {
    assert!(input.is_ascii(), "mutation corpus fixtures must stay ASCII");
    let mut state = CORPUS_SEED
        ^ (fixture_index as u64).wrapping_mul(0x9e3779b97f4a7c15)
        ^ (case_index as u64).wrapping_mul(0xbf58476d1ce4e5b9);
    let mut bytes = input.as_bytes().to_vec();
    let pos = (next64(&mut state) as usize) % bytes.len();
    let operation = next64(&mut state) % 8;
    const STRUCTURAL: &[u8] = b"{}[],:\"\\";
    const DIGITS: &[u8] = b"0123456789";
    match operation {
        0 => bytes.truncate(pos + 1),
        1 => {
            bytes.remove(pos);
        }
        2 => {
            let byte = bytes[pos];
            bytes.insert(pos, byte);
        }
        3 => {
            bytes[pos] = STRUCTURAL[(next64(&mut state) as usize) % STRUCTURAL.len()];
        }
        4 => bytes.insert(
            pos,
            STRUCTURAL[(next64(&mut state) as usize) % STRUCTURAL.len()],
        ),
        5 => {
            bytes[pos] = DIGITS[(next64(&mut state) as usize) % DIGITS.len()];
        }
        6 => bytes.insert(pos, b'\x1f'),
        _ => {
            let other = (pos + 1) % bytes.len();
            bytes.swap(pos, other);
        }
    }
    String::from_utf8(bytes).expect("ASCII-to-ASCII mutations must remain valid UTF-8")
}

fn nested_array(depth: usize) -> String {
    let mut input = "[".repeat(depth);
    input.push('0');
    input.push_str(&"]".repeat(depth));
    input
}

#[test]
fn deterministic_mutation_corpus_is_bounded_and_never_panics() {
    let mut digest = FNV_OFFSET;
    let mut cases = 0_usize;
    let mut valid = 0_usize;
    let mut errors = 0_usize;

    for (fixture_index, input) in FIXTURES.iter().enumerate() {
        for case_index in 0..CASES_PER_FIXTURE {
            let mutant = mutate_ascii(input, fixture_index, case_index);
            assert!(
                mutant.len() <= input.len() + 1,
                "mutation must be bounded to one inserted byte"
            );
            digest = fnv_bytes(digest, mutant.as_bytes());
            let result = catch_unwind(AssertUnwindSafe(|| parse(&mutant)));
            let outcome = match result {
                Ok(Ok(_)) => {
                    valid += 1;
                    b'O'
                }
                Ok(Err(err)) => {
                    errors += 1;
                    assert!(!err.is_empty(), "error diagnostic must be non-empty");
                    b'E'
                }
                Err(_) => panic!(
                    "parse panicked for fixture {fixture_index} mutation {case_index}: {mutant:?}"
                ),
            };
            digest = fnv_bytes(digest, &[outcome]);
            cases += 1;
        }
    }

    assert_eq!(cases, FIXTURES.len() * CASES_PER_FIXTURE);
    assert_eq!(valid + errors, cases);
    assert_eq!(
        (valid, errors, digest),
        (98, 286, 16795457454803480248),
        "deterministic mutation corpus summary changed"
    );
}

#[test]
fn json_nesting_boundary_is_exact_and_error_only() {
    let accepted_depth = nested_array(64);
    let err = parse(&accepted_depth).expect_err("a bare array is not a scene object");
    assert_eq!(err, "scene: expected a JSON object");

    let rejected_depth = nested_array(65);
    let err = parse(&rejected_depth).expect_err("65 nested arrays exceed the parser bound");
    assert!(
        err.starts_with("scene json: JSON nesting is too deep at character "),
        "unexpected nesting error: {err}"
    );
}
