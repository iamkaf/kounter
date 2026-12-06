use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::FileExt;
use std::path::Path;

/// A system file opened once and re-read from offset 0 each tick, into a buffer that is kept
/// between reads. Works for `/proc/stat`-style files and sysfs attributes, which regenerate
/// their contents on every read from the start.
#[derive(Debug)]
pub struct SysFile {
    file: File,
    /// Only grows; `read` returns the filled prefix.
    buf: Vec<u8>,
}

impl SysFile {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        Ok(Self {
            file: File::open(path)?,
            buf: Vec::new(),
        })
    }

    pub fn read(&mut self) -> io::Result<&[u8]> {
        let n = pread_all(&self.file, &mut self.buf)?;
        Ok(&self.buf[..n])
    }
}

/// Read all of `file` from offset 0 into `buf` and return the length read. `buf` only grows,
/// and its contents past the returned length are stale.
pub fn pread_all(file: &File, buf: &mut Vec<u8>) -> io::Result<usize> {
    if buf.len() < 4096 {
        buf.resize(4096, 0);
    }
    let mut len = 0;
    loop {
        if len == buf.len() {
            buf.resize(buf.len() * 2, 0);
        }
        match file.read_at(&mut buf[len..], len as u64) {
            Ok(0) => return Ok(len),
            Ok(n) => len += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// Read a whole file into `buf`, reusing its allocation.
pub fn read_into(path: &str, buf: &mut Vec<u8>) -> io::Result<()> {
    buf.clear();
    File::open(path)?.read_to_end(buf)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    /// The sampler relies on an open `/proc` file regenerating its contents when read again
    /// from offset 0.
    #[test]
    fn open_proc_file_rereads_fresh() {
        let mut f = SysFile::open("/proc/self/stat").unwrap();
        let before = parse::pid_stat(f.read().unwrap()).unwrap().cpu_ticks;
        let start = std::time::Instant::now();
        let mut x = 0u64;
        while start.elapsed() < std::time::Duration::from_millis(100) {
            x = std::hint::black_box(x.wrapping_add(1));
        }
        let after = parse::pid_stat(f.read().unwrap()).unwrap().cpu_ticks;
        assert!(after > before, "{before} -> {after}");
    }

    #[test]
    fn grows_for_big_files() {
        let path = std::env::temp_dir().join(format!("kounter-test-{}", std::process::id()));
        let data: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&path, &data).unwrap();
        let mut f = SysFile::open(&path).unwrap();
        let read = f.read().unwrap().to_vec();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(read, data);
    }
}
