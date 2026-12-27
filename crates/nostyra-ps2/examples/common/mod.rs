//! Pictures as PNG files, without packing them.

use std::path::Path;

fn check(data: &[u8]) -> u32 {
    let mut sum = u32::MAX;
    for byte in data {
        sum ^= u32::from(*byte);
        for _ in 0..8 {
            sum = sum >> 1 ^ if sum & 1 != 0 { 0xEDB8_8320 } else { 0 };
        }
    }
    !sum
}

pub fn save_png(path: &Path, [width, height]: [u32; 2], rgba: &[u8]) -> std::io::Result<()> {
    let mut lines = Vec::new();
    for line in rgba.chunks_exact(width as usize * 4) {
        lines.push(0);
        lines.extend(line.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]));
    }
    let mut packed = vec![0x78, 0x01];
    let count = lines.len().div_ceil(65535);
    for (i, part) in lines.chunks(65535).enumerate() {
        packed.push(u8::from(i + 1 == count));
        packed.extend((part.len() as u16).to_le_bytes());
        packed.extend((!(part.len() as u16)).to_le_bytes());
        packed.extend(part);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &lines {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    packed.extend((b << 16 | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = [width.to_be_bytes(), height.to_be_bytes()].concat();
    header.extend([8, 2, 0, 0, 0]);
    for (name, data) in [
        (b"IHDR", &header),
        (b"IDAT", &packed),
        (b"IEND", &Vec::new()),
    ] {
        out.extend((data.len() as u32).to_be_bytes());
        let part = [&name[..], data].concat();
        out.extend(&part);
        out.extend(check(&part).to_be_bytes());
    }
    std::fs::write(path, out)
}
