//! A fixed scene to exercise the complete raw-frame path before v1 lands.
use std::io::{self, Write};

pub const WIDTH: usize = 160;
pub const HEIGHT: usize = 90;
pub const FRAMES: usize = 24;

pub fn render(out: &mut impl Write) -> io::Result<()> {
    let mut buf = vec![0_u8; WIDTH * HEIGHT * 4];
    for i in 0..FRAMES {
        let x0 = (WIDTH - 16) * i / (FRAMES - 1);
        for (index, pixel) in buf.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = index % WIDTH;
            let y = index / WIDTH;
            let inside = (x0..x0 + 16).contains(&x) && (37..53).contains(&y);
            pixel.copy_from_slice(if inside {
                &[255, 168, 38, 255]
            } else {
                &[14, 20, 32, 255]
            });
        }
        out.write_all(&buf)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_motion_and_frame_size() {
        let mut buf = Vec::new();
        render(&mut buf).unwrap();
        let stride = WIDTH * HEIGHT * 4;
        assert_eq!(buf.len(), FRAMES * stride);
        for i in 0..FRAMES {
            let start = i * stride + 37 * WIDTH * 4;
            let row = &buf[start..start + WIDTH * 4];
            let x = 144 * i / 23;
            assert_eq!(&row[x * 4..x * 4 + 4], &[255, 168, 38, 255]);
            let pixels = row.as_chunks::<4>().0;
            assert_eq!(pixels.iter().filter(|p| p[0] == 255).count(), 16);
        }
    }
}
