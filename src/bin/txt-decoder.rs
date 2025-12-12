use hoteldusk_tools::util::{ReadExt, decompress};
use std::{error::Error, path::Path};

fn main() -> Result<(), Box<dyn Error>> {
    let txt_files = std::env::args_os()
        .skip(1)
        .filter(|arg| {
            Path::new(&arg)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
        })
        .collect::<Vec<_>>();

    if txt_files.is_empty() {
        println!("Usage: txt_decoder txt_file(s) ...");
        return Ok(());
    }

    for txt_file in &txt_files {
        let mut data = std::fs::read(txt_file)?;

        if let Ok(decompressed) = decompress(&mut data.as_slice()) {
            data = decompressed;
        }

        // text is already in plain-text
        if !data.iter().any(|&byte| byte == 0) {
            std::fs::write(txt_file, data)
                .inspect_err(|err| eprintln!("{err}"))
                .ok();
            continue;
        }

        let lines_count: u32 = data.as_slice().read_le()?;
        let lines_start = 4 + lines_count * 4;
        let (_lines_offset, text_data) = data.split_at_mut(lines_start as usize);
        text_data.iter_mut().for_each(|byte| {
            if *byte == 0 {
                *byte = 0x0A; // replace null byte with newline
            }
        });

        std::fs::write(txt_file, text_data)
            .inspect_err(|err| eprintln!("{err}"))
            .ok();
    }

    Ok(())
}
