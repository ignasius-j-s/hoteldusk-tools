use hoteldusk_tools::util::{Color, ReadExt};
use rgb::FromSlice;
use std::{
    error::Error,
    io::{Cursor, Read, Seek},
    path::Path,
};

const FRAME_DURATION_MS: i32 = 150;

fn main() -> Result<(), Box<dyn Error>> {
    let anm_files = std::env::args_os()
        .skip(1)
        .filter(|arg| {
            Path::new(&arg)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("anm"))
        })
        .collect::<Vec<_>>();

    if anm_files.is_empty() {
        println!("Usage: anm2webp anm_file(s) ...");
        return Ok(());
    }

    let mut resizer = resize::new(
        256,
        256,
        512,
        512,
        resize::Pixel::RGBA8,
        resize::Type::Point,
    )
    .unwrap();

    for file in &anm_files {
        let data = std::fs::read(file)?;
        let output = Path::new(file).with_extension("webp");

        let mut reader = Cursor::new(&data);
        let _unknown: u32 = reader.read_le()?;
        let frame_count: u32 = reader.read_le()?;
        let _some_len: u32 = reader.read_le()?;
        let default_color_index: u32 = reader.read_le()?;
        let width: u16 = reader.read_le()?;
        let height: u16 = reader.read_le()?;
        let _frame: u16 = reader.read_le()?;
        let _frame: u16 = reader.read_le()?;
        let _frame: u16 = reader.read_le()?;

        let mut frames: Vec<Vec<u8>> = Vec::with_capacity(frame_count as usize);
        reader.set_position(32);
        for _ in 0..frame_count {
            let pos = reader.read_le::<u32>()? as usize;
            let len = reader.read_le::<u32>()? as usize;
            reader.seek_relative(8)?; // skip unknown
            let mut frame_data = &data[pos..][..len];
            let zero: u32 = frame_data.read_le()?;
            let compressed_len: u32 = frame_data.read_le()?;
            let palette_len: u32 = frame_data.read_le()?;
            let palette_count = (palette_len / 2) as usize;
            let _some_pos: u32 = frame_data.read_le()?;
            let (compressed, mut palette_data) = frame_data.split_at(compressed_len as usize);

            assert!(zero == 0);

            let mut buf = [0; 2];
            let mut palette = Vec::with_capacity(palette_count);
            for _ in 0..palette_count {
                palette_data.read_exact(&mut buf)?;
                let color = Color::from_rgb555(buf);
                palette.push(color);
            }

            if let Some(frame) = decompress_frame(
                compressed,
                width,
                height,
                frames.last(),
                &palette,
                default_color_index as usize,
            ) {
                frames.push(frame);
            } else {
                continue;
            };
        }

        for frame in &mut frames {
            let rotated = rotate_90ccw(frame, width as _, height as _);
            let enlarged_frame = enlarge_canvas(&rotated, height as _, width as _, 256, 256);
            let mut resampled_frame = vec![0_u8; 512 * 512 * 4];
            resizer
                .resize(enlarged_frame.as_rgba(), resampled_frame.as_rgba_mut())
                .unwrap();
            *frame = resampled_frame;
        }

        write_webp(&output, &frames, 512, 512);
    }

    Ok(())
}

fn write_webp(output: &Path, frames: &[Vec<u8>], width: u32, height: u32) {
    let mut config = webp::WebPConfig::new().unwrap();
    config.lossless = 1;
    config.alpha_filtering = 0;
    config.alpha_compression = 0;
    config.quality = 100.0;
    config.filter_sharpness = 0; // off
    config.filter_strength = 0; // off
    config.autofilter = 0;
    config.preprocessing = 0; // none

    let mut encoder = webp::AnimEncoder::new(width, height, &config);
    encoder.set_bgcolor([255; 4]);
    encoder.set_loop_count(0); // infinite loop.

    for (i, frame) in frames.iter().enumerate() {
        let anim_frame =
            webp::AnimFrame::from_rgba(frame, width, height, i as i32 * FRAME_DURATION_MS);
        encoder.add_frame(anim_frame);
    }

    let webp = encoder.encode();
    if let Err(err) = std::fs::write(output, &*webp) {
        eprintln!("{err}")
    };
}

fn decompress_frame(
    mut input: &[u8],
    width: u16,
    height: u16,
    maybe_prev_frame: Option<&Vec<u8>>,
    palette: &[Color],
    _default_color_index: usize,
) -> Option<Vec<u8>> {
    let palette_count = palette.len();
    let mut frame = Vec::with_capacity(width as usize * height as usize * 4);

    // workaround for Br_bracelet_.anm
    // this one use a bit different decompression method
    let bracelet = input.len() == 49540;

    while let Ok(ctrl) = input.read_le::<u8>() {
        let f1 = (ctrl >> 7) & 1 == 1;
        let f2 = (ctrl >> 6) & 1 == 1;

        match (f1, f2) {
            (true, _) => {
                let count = (ctrl & 0x7F) as usize;

                match maybe_prev_frame {
                    Some(prev_frame) => {
                        let pos = frame.len();
                        let len = count * 4;
                        let colors = &prev_frame[pos..][..len];
                        frame.extend(colors);
                    }
                    None => frame.extend(std::iter::repeat_n(0, count * 4)),
                }
            }
            // workaround for bradley's bracelet image
            (false, _) if bracelet => {
                let count = (ctrl & 0x7F) as usize;

                for _ in 0..count {
                    let color_index = input.read_le::<u8>().ok()? as usize;
                    let color = palette[color_index % palette_count].as_ref();
                    frame.extend(color);
                }
            }
            (false, true) => {
                let count = (ctrl & 0x3F) as usize;

                let color_index = input.read_le::<u8>().ok()? as usize;
                let color = palette[color_index % palette_count].as_ref();
                frame.extend(color.iter().cycle().take(count * 4));
            }
            (false, false) => {
                let count = (ctrl & 0x3F) as usize;

                for _ in 0..count {
                    let color_index = input.read_le::<u8>().ok()? as usize;
                    let color = palette[color_index % palette_count].as_ref();
                    frame.extend(color);
                }
            }
        }
    }

    Some(frame)
}

fn rotate_90ccw(src: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut dst = vec![0; width * height * 4];
    let rwidth = height;

    for y in 0..height {
        for x in 0..width {
            let src_index = (y * width + x) * 4;
            let rx = y;
            let ry = width - 1 - x;
            let dst_index = (ry * rwidth + rx) * 4;

            dst[dst_index + 0] = src[src_index + 0];
            dst[dst_index + 1] = src[src_index + 1];
            dst[dst_index + 2] = src[src_index + 2];
            dst[dst_index + 3] = src[src_index + 3];
        }
    }

    dst
}

fn enlarge_canvas(
    src: &[u8],
    width: usize,
    height: usize,
    nwidth: usize,
    nheight: usize,
) -> Vec<u8> {
    if nwidth < width || nheight < height {
        panic!("new dimensions is smaller");
    }

    let mut dst = vec![0; nwidth * nheight * 4];
    let x_offset = (nwidth - width) / 2;
    let y_offset = nheight - height;

    for y in 0..height {
        for x in 0..width {
            let src_index = (y * width + x) * 4;
            let dst_index = ((y_offset + y) * nwidth + (x_offset + x)) * 4;

            dst[dst_index + 0] = src[src_index + 0];
            dst[dst_index + 1] = src[src_index + 1];
            dst[dst_index + 2] = src[src_index + 2];
            dst[dst_index + 3] = src[src_index + 3];
        }
    }

    dst
}
