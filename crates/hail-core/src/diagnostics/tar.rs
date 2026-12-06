pub(super) const BLOCK: usize = 512;
const NAME_LEN: usize = 100;
const MODE: &[u8] = b"0000600\0";
const OWNER: &[u8] = b"0000000\0";

pub(super) fn entry_size(content_len: usize) -> usize {
    BLOCK + content_len.div_ceil(BLOCK) * BLOCK
}

pub(super) fn end_size() -> usize {
    2 * BLOCK
}

fn octal(field: &mut [u8], value: u64) {
    let digits = field.len() - 1;
    let text = format!("{value:0digits$o}");
    field[..digits].copy_from_slice(&text.as_bytes()[text.len() - digits..]);
    field[digits] = 0;
}

pub(super) fn append(archive: &mut Vec<u8>, name: &str, mtime: u64, content: &[u8]) {
    assert!(
        name.len() < NAME_LEN && name.is_ascii(),
        "tar entry names are fixed ASCII constants"
    );
    let mut header = [0u8; BLOCK];
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[100..108].copy_from_slice(MODE);
    header[108..116].copy_from_slice(OWNER);
    header[116..124].copy_from_slice(OWNER);
    octal(&mut header[124..136], content.len() as u64);
    octal(&mut header[136..148], mtime);
    header[148..156].fill(b' ');
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    let checksum: u64 = header.iter().map(|byte| u64::from(*byte)).sum();
    octal(&mut header[148..155], checksum);
    archive.extend_from_slice(&header);
    archive.extend_from_slice(content);
    let padding = content.len().div_ceil(BLOCK) * BLOCK - content.len();
    archive.resize(archive.len() + padding, 0);
}

pub(super) fn finish(archive: &mut Vec<u8>) {
    archive.resize(archive.len() + end_size(), 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(header: &[u8], range: std::ops::Range<usize>) -> u64 {
        let text = std::str::from_utf8(&header[range]).unwrap();
        u64::from_str_radix(text.trim_end_matches(['\0', ' ']), 8).unwrap()
    }

    #[test]
    fn entry_has_a_valid_ustar_header_and_padded_content() {
        let mut archive = Vec::new();
        append(
            &mut archive,
            "hail-diagnostics/a.txt",
            1_700_000_000,
            b"hello",
        );
        finish(&mut archive);

        assert_eq!(archive.len(), entry_size(5) + end_size());
        let header = &archive[..BLOCK];
        assert_eq!(&header[..22], b"hail-diagnostics/a.txt");
        assert_eq!(field(header, 124..136), 5);
        assert_eq!(field(header, 136..148), 1_700_000_000);
        assert_eq!(&header[257..263], b"ustar\0");
        let mut blank = header.to_vec();
        blank[148..156].fill(b' ');
        let expected: u64 = blank.iter().map(|byte| u64::from(*byte)).sum();
        assert_eq!(field(header, 148..156), expected);
        assert_eq!(&archive[BLOCK..BLOCK + 5], b"hello");
        assert!(archive[BLOCK + 5..].iter().all(|byte| *byte == 0));
    }
}
