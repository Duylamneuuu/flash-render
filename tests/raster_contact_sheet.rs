use flash_render::canvas::Frame;
use flash_render::raster::contact_sheet;

fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Frame {
    let mut frame = Frame::new(width, height).unwrap();
    for pixel in frame.bytes_mut().as_chunks_mut::<4>().0 {
        pixel.copy_from_slice(&rgba);
    }
    frame
}

fn cell_bytes(sheet: &Frame, cell_x: u32, cell_y: u32, width: u32, height: u32) -> Vec<u8> {
    let mut cell = Vec::new();
    let row_len = width as usize * 4;
    for row in 0..height {
        let start = (((cell_y + row) * sheet.width() + cell_x) * 4) as usize;
        cell.extend_from_slice(&sheet.bytes()[start..start + row_len]);
    }
    cell
}

#[test]
fn each_cell_matches_the_chosen_frame_in_row_major_order() {
    let colors = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [255, 255, 0, 128],
        [9, 8, 7, 6],
    ];
    let frames: Vec<Frame> = colors.iter().map(|color| solid(2, 2, *color)).collect();
    let sheet = contact_sheet(&frames, 2).unwrap();
    assert_eq!((sheet.width(), sheet.height()), (4, 6));

    for (index, frame) in frames.iter().enumerate() {
        let x = (index as u32 % 2) * 2;
        let y = (index as u32 / 2) * 2;
        assert_eq!(
            cell_bytes(&sheet, x, y, 2, 2),
            frame.bytes(),
            "cell {index} must exactly match its chosen frame"
        );
    }
    assert_eq!(
        cell_bytes(&sheet, 2, 4, 2, 2),
        vec![0; 16],
        "unused trailing cell must stay transparent black"
    );
}

#[test]
fn non_square_count_places_partial_last_row_without_dropping_cells() {
    let frames: Vec<Frame> = (0..4)
        .map(|index| solid(3, 1, [index, 20, 30, 255]))
        .collect();
    let sheet = contact_sheet(&frames, 3).unwrap();
    assert_eq!((sheet.width(), sheet.height()), (9, 2));
    for (index, frame) in frames.iter().enumerate() {
        assert_eq!(
            cell_bytes(&sheet, (index as u32 % 3) * 3, index as u32 / 3, 3, 1),
            frame.bytes(),
            "cell {index} moved"
        );
    }
    assert_eq!(cell_bytes(&sheet, 6, 1, 3, 1), vec![0; 12]);
}

#[test]
fn invalid_inputs_and_overflow_are_rejected_before_allocation() {
    assert!(contact_sheet(&[], 1).unwrap_err().contains("at least one"));
    let frame = solid(1, 1, [1, 2, 3, 4]);
    assert!(contact_sheet(std::slice::from_ref(&frame), 0)
        .unwrap_err()
        .contains("columns"));

    let mismatched = solid(2, 1, [1, 2, 3, 4]);
    assert!(contact_sheet(&[frame.clone(), mismatched], 1)
        .unwrap_err()
        .contains("dimensions differ"));

    let wide = solid(2, 1, [1, 2, 3, 4]);
    assert!(contact_sheet(&[wide], u32::MAX)
        .unwrap_err()
        .contains("overflow"));

    assert!(contact_sheet(&[frame], u32::MAX)
        .unwrap_err()
        .contains("contact sheet dimensions"));
}
