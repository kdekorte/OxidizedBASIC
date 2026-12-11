//! File I/O for the interpreter: VB's sequential files. A file is opened under
//! a number (`Open ... As #1`), read with `Input #` or `Line Input #`, written
//! with `Print #` or `Write #`, and closed with `Close`. Relative file names
//! are in the project's folder (`base_dir`), as `LoadPicture` resolves them.

use crate::{err, ExecResult};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};

/// VB's largest file number.
pub const MAX_FILE_NUMBER: i64 = 511;

/// One open file: its path, and how it is read or written.
pub enum OpenFile {
    /// Opened for `Input`: the lines not read yet, and the file's path.
    Input {
        lines: std::collections::VecDeque<String>,
        /// A separate character stream for `Input$(count, #n)`. Sequential
        /// field and line input keep their existing VB-oriented cursors.
        chars: std::collections::VecDeque<char>,
        /// The fields of the line being read by `Input #`, not yet used.
        fields: std::collections::VecDeque<Field>,
        /// The file on disk, so `Lof` can report its length.
        full: std::path::PathBuf,
    },
    /// Opened for `Output` or `Append`: the writer, and the file on disk.
    Output {
        file: std::io::BufWriter<std::fs::File>,
        full: std::path::PathBuf,
    },
    /// Opened `For Random` or `For Binary`: read and written by byte position.
    /// `record_len` is the size of a random record (1 for binary files).
    Direct {
        file: std::fs::File,
        record_len: usize,
        /// `true` for `For Binary`: values are written unpadded.
        binary: bool,
        /// Byte offset of the next `Get`/`Put` in a binary file (set by `Seek`).
        pos: u64,
    },
}

/// One value read by `Input #`: a quoted or text field, or a bare field that
/// may be a number.
pub enum Field {
    Text(String),
    Number(String),
}

/// Split one line into `Input #` fields: comma-separated, a quoted field keeps
/// its commas, and the quotes are removed.
pub fn split_fields(line: &str) -> std::collections::VecDeque<Field> {
    let mut out = std::collections::VecDeque::new();
    let mut chars = line.chars().peekable();
    loop {
        // skip the blanks before a field
        while matches!(chars.peek(), Some(' ') | Some('\t')) {
            chars.next();
        }
        if chars.peek().is_none() {
            break;
        }
        if chars.peek() == Some(&'"') {
            chars.next();
            let mut s = String::new();
            for c in chars.by_ref() {
                if c == '"' {
                    break;
                }
                s.push(c);
            }
            out.push_back(Field::Text(s));
        } else {
            let mut s = String::new();
            while let Some(&c) = chars.peek() {
                if c == ',' {
                    break;
                }
                s.push(c);
                chars.next();
            }
            let t = s.trim().to_string();
            out.push_back(Field::Number(t));
        }
        // the comma after a field, if any
        while matches!(chars.peek(), Some(' ') | Some('\t')) {
            chars.next();
        }
        if chars.peek() == Some(&',') {
            chars.next();
        } else {
            break;
        }
    }
    out
}

#[derive(Default)]
pub struct FileTable {
    files: BTreeMap<i64, OpenFile>,
    /// The record ranges locked on each open file (`Lock`): `(from, to)`, inclusive.
    /// A plain `Lock #n` locks the whole file, as `(1, u64::MAX)`.
    locks: BTreeMap<i64, Vec<(u64, u64)>>,
}

impl FileTable {
    /// Check a file number is in VB's range.
    pub fn check_number(n: i64) -> ExecResult<()> {
        if (1..=MAX_FILE_NUMBER).contains(&n) {
            Ok(())
        } else {
            err(52, "Bad file name or number")
        }
    }

    /// Whether file `n` is open `For Binary` (its `Get`/`Put` move by bytes, not
    /// by records).
    pub fn is_binary(&self, n: i64) -> bool {
        matches!(
            self.files.get(&n),
            Some(OpenFile::Direct { binary: true, .. })
        )
    }

    /// Whether file `n` is open.
    pub fn is_open(&self, n: i64) -> bool {
        self.files.contains_key(&n)
    }

    /// Open `path` under number `n`, in `mode`. `full` is the path to open
    /// (the project's folder, resolved). Errors as VB does: 52 for a bad
    /// number, 55 when the number is already in use, 53 when an input file is
    /// missing.
    pub fn open(
        &mut self,
        n: i64,
        path: &str,
        full: &std::path::Path,
        mode: oxbasic_ast::FileMode,
        record_len: Option<i64>,
    ) -> ExecResult<()> {
        Self::check_number(n)?;
        if self.is_open(n) {
            return err(55, "File already open");
        }
        let entry = match mode {
            oxbasic_ast::FileMode::Input => {
                let file = std::fs::File::open(full).map_err(|_| not_found(path))?;
                let text = std::fs::read_to_string(full).map_err(|_| not_found(path))?;
                let lines = BufReader::new(file)
                    .lines()
                    .map(|l| l.unwrap_or_default())
                    .collect();
                OpenFile::Input {
                    fields: std::collections::VecDeque::new(),
                    lines,
                    chars: text.chars().collect(),
                    full: full.to_path_buf(),
                }
            }
            oxbasic_ast::FileMode::Output | oxbasic_ast::FileMode::Append => {
                let file = std::fs::OpenOptions::new()
                    .create(true)
                    .write(true)
                    .append(mode == oxbasic_ast::FileMode::Append)
                    .truncate(mode == oxbasic_ast::FileMode::Output)
                    .open(full)
                    .map_err(|e| io_error(path, e))?;
                OpenFile::Output {
                    file: std::io::BufWriter::new(file),
                    full: full.to_path_buf(),
                }
            }
            oxbasic_ast::FileMode::Random | oxbasic_ast::FileMode::Binary => {
                // a random or binary file is created when it is missing
                let file = std::fs::OpenOptions::new()
                    .create(true)
                    .truncate(false)
                    .read(true)
                    .write(true)
                    .open(full)
                    .map_err(|e| io_error(path, e))?;
                OpenFile::Direct {
                    file,
                    record_len: record_len.unwrap_or(128).max(1) as usize,
                    binary: mode == oxbasic_ast::FileMode::Binary,
                    pos: 0,
                }
            }
        };
        self.files.insert(n, entry);
        Ok(())
    }

    /// `Lock #n [, range]`: locks file `n` (or the records `from` to `to`). A
    /// range that overlaps one already locked is error 70, Permission denied.
    /// The file must be open (error 52).
    pub fn lock(&mut self, n: i64, range: Option<(u64, u64)>) -> ExecResult<()> {
        if !self.is_open(n) {
            return err(52, "Bad file name or number");
        }
        let r = range.unwrap_or((1, u64::MAX));
        let held = self.locks.entry(n).or_default();
        if held.iter().any(|&(a, b)| a <= r.1 && r.0 <= b) {
            return err(70, "Permission denied");
        }
        held.push(r);
        Ok(())
    }

    /// `Unlock #n [, range]`: releases a lock made by `Lock` with the same range.
    /// A range that was not locked is error 70, as VB gives for an unknown lock.
    pub fn unlock(&mut self, n: i64, range: Option<(u64, u64)>) -> ExecResult<()> {
        if !self.is_open(n) {
            return err(52, "Bad file name or number");
        }
        let r = range.unwrap_or((1, u64::MAX));
        let held = self.locks.entry(n).or_default();
        match held.iter().position(|&x| x == r) {
            Some(i) => {
                held.remove(i);
                Ok(())
            }
            None => err(70, "Permission denied"),
        }
    }

    /// Close file `n` also releases its locks.
    fn forget_locks(&mut self, n: i64) {
        self.locks.remove(&n);
    }

    /// Close file `n`; an unopened number is error 52 in VB. Closing an
    /// output file writes its buffered text.
    pub fn close(&mut self, n: i64) -> ExecResult<()> {
        self.forget_locks(n);
        match self.files.remove(&n) {
            Some(OpenFile::Output { mut file, .. }) => file.flush().map_err(|e| io_error("", e)),
            Some(_) => Ok(()),
            None => err(52, "Bad file name or number"),
        }
    }

    /// Close every open file, writing what is buffered.
    pub fn close_all(&mut self) -> ExecResult<()> {
        let open: Vec<i64> = self.files.keys().copied().collect();
        for n in open {
            self.close(n)?;
        }
        Ok(())
    }

    /// The next `Input #` field of file `n`. An input file keeps the fields of
    /// its current line; when they are used up, the next line is read. Error
    /// 62 past the end of the file.
    pub fn next_field(&mut self, n: i64) -> ExecResult<Field> {
        loop {
            match self.files.get_mut(&n) {
                Some(OpenFile::Input { lines, fields, .. }) => {
                    if let Some(field) = fields.pop_front() {
                        return Ok(field);
                    }
                    match lines.pop_front() {
                        Some(line) => *fields = split_fields(&line),
                        None => return err(62, "Input past end of file"),
                    }
                }
                Some(OpenFile::Output { .. }) | Some(OpenFile::Direct { .. }) => {
                    return err(54, "Bad file mode")
                }
                None => return err(52, "Bad file name or number"),
            }
        }
    }

    /// The next line of input file `n`, without its line break; error 62 at
    /// the end of the file, or 52 when `n` is not open for input.
    pub fn read_line(&mut self, n: i64) -> ExecResult<String> {
        match self.files.get_mut(&n) {
            Some(OpenFile::Input { lines, .. }) => match lines.pop_front() {
                Some(line) => Ok(line),
                None => err(62, "Input past end of file"),
            },
            Some(OpenFile::Output { .. }) | Some(OpenFile::Direct { .. }) => {
                err(54, "Bad file mode")
            }
            None => err(52, "Bad file name or number"),
        }
    }

    /// `Input$(count, #n)`: read at most `count` characters from an input file.
    pub fn read_chars(&mut self, n: i64, count: usize) -> ExecResult<String> {
        match self.files.get_mut(&n) {
            Some(OpenFile::Input { chars, .. }) => {
                Ok(chars.drain(..count.min(chars.len())).collect())
            }
            Some(OpenFile::Output { .. }) | Some(OpenFile::Direct { .. }) => {
                err(54, "Bad file mode")
            }
            None => err(52, "Bad file name or number"),
        }
    }

    /// Whether input file `n` has no more lines (`EOF(n)`).
    pub fn at_end(&self, n: i64) -> ExecResult<bool> {
        match self.files.get(&n) {
            Some(OpenFile::Input { lines, .. }) => Ok(lines.is_empty()),
            Some(OpenFile::Output { .. }) | Some(OpenFile::Direct { .. }) => {
                err(54, "Bad file mode")
            }
            None => err(52, "Bad file name or number"),
        }
    }

    /// Write `text` and a line break to output file `n`; error 52 when `n`
    /// is not open for output.
    pub fn write_line(&mut self, n: i64, text: &str) -> ExecResult<()> {
        match self.files.get_mut(&n) {
            Some(OpenFile::Output { file, .. }) => {
                writeln!(file, "{}", text).map_err(|e| io_error("", e))
            }
            Some(OpenFile::Input { .. }) | Some(OpenFile::Direct { .. }) => {
                err(54, "Bad file mode")
            }
            None => err(52, "Bad file name or number"),
        }
    }

    /// `Seek #n, pos`: moves a binary or random file to 1-based position `pos`
    /// (a byte for binary files, a record for random files). Error 52 when
    /// `n` is not open for direct access.
    pub fn seek(&mut self, n: i64, pos: i64) -> ExecResult<()> {
        match self.files.get_mut(&n) {
            Some(OpenFile::Direct {
                pos: p,
                record_len,
                binary,
                ..
            }) => {
                if pos < 1 {
                    return err(63, "Bad record number");
                }
                // a random file's position is a record number; a binary one is a byte
                *p = if *binary {
                    pos as u64 - 1
                } else {
                    (pos as u64 - 1) * (*record_len as u64)
                };
                Ok(())
            }
            Some(_) => err(54, "Bad file mode"),
            None => err(52, "Bad file name or number"),
        }
    }

    /// `Loc(n)`: for a random file the number of the last record read or
    /// written; for a binary file the byte position of the next read or
    /// write (1-based). Error 52 when `n` is not open for direct access.
    pub fn loc(&self, n: i64) -> ExecResult<i64> {
        match self.files.get(&n) {
            Some(OpenFile::Direct {
                pos, record_len, ..
            }) => {
                let rec = *record_len as u64;
                Ok(if rec == 1 {
                    *pos as i64 + 1
                } else {
                    (*pos / rec) as i64
                })
            }
            Some(_) => err(54, "Bad file mode"),
            None => err(52, "Bad file name or number"),
        }
    }

    /// `Seek(n)`: the next byte for a binary file or next record for random.
    pub fn seek_position(&self, n: i64) -> ExecResult<i64> {
        match self.files.get(&n) {
            Some(OpenFile::Direct {
                pos,
                record_len,
                binary,
                ..
            }) => Ok(if *binary {
                *pos as i64 + 1
            } else {
                (*pos / *record_len as u64) as i64 + 1
            }),
            Some(_) => err(54, "Bad file mode"),
            None => err(52, "Bad file name or number"),
        }
    }

    /// `Lof(n)`: the length of file `n` in bytes, for any open mode. A sequential
    /// `Output` file is flushed first, so the text still in its buffer counts.
    pub fn lof(&mut self, n: i64) -> ExecResult<i64> {
        use std::io::Write as _;
        match self.files.get_mut(&n) {
            Some(OpenFile::Direct { file, .. }) => match file.metadata() {
                Ok(m) => Ok(m.len() as i64),
                Err(e) => Err(io_error("", e)),
            },
            Some(OpenFile::Input { full, .. }) => match std::fs::metadata(full) {
                Ok(m) => Ok(m.len() as i64),
                Err(e) => Err(io_error("", e)),
            },
            Some(OpenFile::Output { file, full }) => {
                file.flush().map_err(|e| io_error("", e))?;
                match std::fs::metadata(full) {
                    Ok(m) => Ok(m.len() as i64),
                    Err(e) => Err(io_error("", e)),
                }
            }
            None => err(52, "Bad file name or number"),
        }
    }

    /// `FreeFile`: the lowest file number not in use (1 to 511), as VB gives.
    /// Error 67 (too many files) when every number is taken.
    pub fn free_file(&self) -> ExecResult<i64> {
        (1..=MAX_FILE_NUMBER)
            .find(|n| !self.files.contains_key(n))
            .ok_or_else(|| err::<i64>(67, "Too many files").unwrap_err())
    }

    /// `Get #n, [recnum], target`: reads `record_len` bytes at `recnum` (a
    /// random file) or at the current position (binary), and returns them.
    /// `recnum` is 1-based. Error 62 past the end of the file.
    pub fn get_record(
        &mut self,
        n: i64,
        recnum: Option<i64>,
        size: Option<usize>,
    ) -> ExecResult<Vec<u8>> {
        use std::io::{Read, Seek as _, SeekFrom};
        match self.files.get_mut(&n) {
            Some(OpenFile::Direct {
                file,
                record_len,
                pos,
                ..
            }) => {
                if let Some(r) = recnum {
                    if r < 1 {
                        return err(63, "Bad record number");
                    }
                    *pos = (r as u64 - 1) * (*record_len as u64);
                }
                // a random file reads a whole record; a binary `Get` reads the
                // bytes of the variable it fills
                let want = size.unwrap_or(*record_len);
                file.seek(SeekFrom::Start(*pos))
                    .map_err(|e| io_error("", e))?;
                let mut buf = vec![0u8; want];
                let mut got = 0;
                while got < buf.len() {
                    match file.read(&mut buf[got..]) {
                        Ok(0) => break,
                        Ok(k) => got += k,
                        Err(e) => return Err(io_error("", e)),
                    }
                }
                if got == 0 {
                    return err(62, "Input past end of file");
                }
                // a short read is padded with spaces, as VB pads it
                for b in buf.iter_mut().skip(got) {
                    *b = b' ';
                }
                *pos += want as u64;
                Ok(buf)
            }
            Some(_) => err(54, "Bad file mode"),
            None => err(52, "Bad file name or number"),
        }
    }

    /// `Put #n, [recnum], bytes`: writes `bytes`, padded or cut to
    /// `record_len`, at `recnum` (random) or the current position (binary).
    pub fn put_record(&mut self, n: i64, recnum: Option<i64>, bytes: &[u8]) -> ExecResult<()> {
        use std::io::{Seek as _, SeekFrom, Write};
        match self.files.get_mut(&n) {
            Some(OpenFile::Direct {
                file,
                record_len,
                pos,
                binary,
                ..
            }) => {
                if let Some(r) = recnum {
                    if r < 1 {
                        return err(63, "Bad record number");
                    }
                    *pos = (r as u64 - 1) * (*record_len as u64);
                }
                // a random file writes one padded record; a record that is larger
                // than the file's record length is an error, as in VB, not cut short
                let out: Vec<u8> = if *binary {
                    bytes.to_vec()
                } else {
                    if bytes.len() > *record_len {
                        return err(63, "Record is longer than the file's record length");
                    }
                    let mut out = vec![b' '; *record_len];
                    out[..bytes.len()].copy_from_slice(bytes);
                    out
                };
                file.seek(SeekFrom::Start(*pos))
                    .map_err(|e| io_error("", e))?;
                file.write_all(&out).map_err(|e| io_error("", e))?;
                *pos += out.len() as u64;
                Ok(())
            }
            Some(_) => err(54, "Bad file mode"),
            None => err(52, "Bad file name or number"),
        }
    }
}

fn not_found(path: &str) -> crate::VbError {
    crate::VbError {
        number: 53,
        description: format!("File not found: {}", path),
        line: None,
    }
}

fn io_error(path: &str, e: std::io::Error) -> crate::VbError {
    crate::VbError {
        number: 75,
        description: format!("Path/File access error: {} {}", path, e),
        line: None,
    }
}
