use std::io::{self, BufRead, Write};

pub fn read(mut reader: impl BufRead, mut writer: impl Write) -> io::Result<bool> {
    let mut reported = false;
    let mut line = Vec::new();
    while reader.read_until(b'\n', &mut line)? != 0 {
        reported |= line == b"artifact-row: as it should\n";
        writer.write_all(&line)?;
        writer.flush()?;
        line.clear();
    }
    Ok(reported)
}

pub fn exit(success: bool, reported: bool) -> i32 {
    i32::from(!(success && reported))
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_successful_report_can_pass() {
        assert_eq!(super::exit(true, true), 0);
        assert_ne!(super::exit(false, true), 0);
        assert_ne!(super::exit(false, false), 0);
        assert_ne!(super::exit(true, false), 0);
    }

    #[test]
    fn the_verdict_is_exact_and_all_output_is_forwarded() {
        let output = b"artifact-row: as it should not\nartifact-row: as it should\n";
        let mut forwarded = Vec::new();
        assert!(super::read(&output[..], &mut forwarded).unwrap());
        assert_eq!(forwarded, output);
        let output = b"artifact-row: as it should";
        let mut forwarded = Vec::new();
        assert!(!super::read(&output[..], &mut forwarded).unwrap());
        assert_eq!(forwarded, output);
        assert!(!super::read(&b"artifact-row: as it should not\n"[..], std::io::sink()).unwrap());
        assert!(!super::read(&b""[..], std::io::sink()).unwrap());
    }
}
