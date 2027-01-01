use flash_render::canvas::{TilePool, BYTES_PER_PIXEL};

fn bytes(width: u32, height: u32) -> usize {
    width as usize * height as usize * BYTES_PER_PIXEL
}

#[test]
fn repeated_borrow_and_release_reuses_odd_edge_tiles_and_tracks_peak() {
    let tile_capacity = bytes(32, 32);
    let mut pool = TilePool::new(32, 32, 3 * tile_capacity).unwrap();

    // Logical sizes are the edge tiles of a 65x35 image split into 32x32 tiles.
    let full = pool.borrow(32, 32).unwrap();
    pool.bytes_mut(full).unwrap().fill(0xAA);
    let right = pool.borrow(1, 32).unwrap();
    let bottom = pool.borrow(32, 3).unwrap();

    let peak = bytes(32, 32) + bytes(1, 32) + bytes(32, 3);
    assert_eq!(pool.live_bytes(), peak);
    assert_eq!(pool.peak_live_bytes(), peak);
    assert_eq!(pool.live_capacity_bytes(), 3 * tile_capacity);
    assert_eq!(pool.allocated_bytes(), 3 * tile_capacity);
    assert_eq!(pool.live_tiles(), 3);

    pool.release(full).unwrap();
    assert_eq!(pool.live_bytes(), bytes(1, 32) + bytes(32, 3));
    assert_eq!(pool.peak_live_bytes(), peak);

    let corner = pool.borrow(1, 3).unwrap();
    assert_eq!(pool.dimensions(corner).unwrap(), (1, 3));
    assert_eq!(pool.bytes(corner).unwrap().len(), bytes(1, 3));
    assert!(pool.bytes(corner).unwrap().iter().all(|byte| *byte == 0));
    assert_eq!(pool.allocated_bytes(), 3 * tile_capacity);
    assert_eq!(pool.peak_live_bytes(), peak);

    pool.release(right).unwrap();
    pool.release(bottom).unwrap();
    pool.release(corner).unwrap();
    assert_eq!(pool.live_bytes(), 0);
    assert_eq!(pool.live_capacity_bytes(), 0);
    assert_eq!(pool.peak_live_bytes(), peak);

    let reused = pool.borrow(32, 32).unwrap();
    assert_eq!(pool.bytes(reused).unwrap().len(), tile_capacity);
    assert!(pool.bytes(reused).unwrap().iter().all(|byte| *byte == 0));
    assert_eq!(pool.allocated_bytes(), 3 * tile_capacity);
}

#[test]
fn byte_bound_rejects_additional_live_tile_until_one_is_released() {
    let tile_capacity = bytes(4, 4);
    let mut pool = TilePool::new(4, 4, 2 * tile_capacity).unwrap();
    let first = pool.borrow(4, 4).unwrap();
    let second = pool.borrow(2, 4).unwrap();
    assert_eq!(pool.allocated_bytes(), 2 * tile_capacity);

    assert!(pool.borrow(1, 1).is_err());
    assert_eq!(pool.live_tiles(), 2);

    pool.release(first).unwrap();
    let third = pool.borrow(1, 1).unwrap();
    assert_eq!(pool.dimensions(third).unwrap(), (1, 1));
    assert_eq!(pool.allocated_bytes(), 2 * tile_capacity);
    assert_eq!(pool.peak_live_bytes(), bytes(4, 4) + bytes(2, 4));
    pool.release(second).unwrap();
    pool.release(third).unwrap();
}

#[test]
fn rejects_invalid_pool_and_borrow_dimensions_before_allocation() {
    assert!(TilePool::new(0, 4, 1024).is_err());
    assert!(TilePool::new(4, 0, 1024).is_err());
    assert!(TilePool::new(4, 4, bytes(4, 4) - 1).is_err());
    assert!(TilePool::new(8193, 1, usize::MAX).is_err());

    let mut pool = TilePool::new(4, 4, bytes(4, 4)).unwrap();
    for dimensions in [(0, 1), (1, 0), (5, 1), (1, 5)] {
        assert!(
            pool.borrow(dimensions.0, dimensions.1).is_err(),
            "dimensions {dimensions:?} must fail"
        );
    }
    assert_eq!(pool.allocated_bytes(), 0);
    assert_eq!(pool.live_bytes(), 0);
}

#[test]
fn stale_reused_and_foreign_leases_are_explicit_errors() {
    let tile_capacity = bytes(2, 2);
    let mut pool = TilePool::new(2, 2, tile_capacity).unwrap();
    let mut other = TilePool::new(2, 2, tile_capacity).unwrap();
    let lease = pool.borrow(2, 2).unwrap();

    assert!(other.release(lease).is_err());
    pool.release(lease).unwrap();
    assert!(pool.release(lease).is_err());
    assert!(pool.bytes(lease).is_err());

    let reused = pool.borrow(1, 1).unwrap();
    assert!(pool.release(lease).is_err());
    assert!(pool.bytes(lease).is_err());
    assert_eq!(pool.dimensions(reused).unwrap(), (1, 1));
}

#[test]
fn visible_bytes_are_tightly_packed_for_partial_tiles() {
    let mut pool = TilePool::new(4, 4, bytes(4, 4)).unwrap();
    let lease = pool.borrow(3, 2).unwrap();
    assert_eq!(pool.bytes(lease).unwrap().len(), bytes(3, 2));
    pool.bytes_mut(lease).unwrap()[0] = 7;
    pool.bytes_mut(lease).unwrap()[bytes(3, 2) - 1] = 9;
    assert_eq!(pool.bytes(lease).unwrap()[0], 7);
    assert_eq!(pool.bytes(lease).unwrap()[bytes(3, 2) - 1], 9);
}
