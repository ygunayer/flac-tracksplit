//! The functions that JavaScript and WebAssembly call each other by.

use crate::{Host, Response, Session};
use std::{
    cell::RefCell,
    io::{self, Read, Seek, SeekFrom},
};
use symphonia_core::io::MediaSource;

const FLAC: u32 = 0;
const CUE: u32 = 1;
/// Asking JavaScript for a bit of a file is slow, so ask for more at once.
const BUFFER_SIZE: usize = 1 << 20;

#[link(wasm_import_module = "page")]
unsafe extern "C" {
    /// Get the size of a file. Sizes and positions are `f64`, as in JavaScript.
    fn size(file: u32) -> f64;
    /// Read from a file. Returns the number of bytes, or -1 if that failed.
    fn read(file: u32, position: f64, to: *mut u8, length: usize) -> i32;
    /// Add to the output.
    fn write(from: *const u8, length: usize);
    /// Take the response to a request.
    fn respond(from: *const u8, length: usize);
    /// Log why the program crashed.
    fn crashed(from: *const u8, length: usize);
}

thread_local! {
    static SESSION: RefCell<Session<Page>> = RefCell::new(Session::new(Page));
}

/// Make space for a request.
#[unsafe(no_mangle)]
pub extern "C" fn allocate(length: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; length].into_boxed_slice()).cast()
}

/// Handle a request, which has to be in memory from [allocate].
///
/// # Safety
///
/// The length has to be the same as the one given to [allocate], and each
/// allocation can only be used once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn handle(request: *mut u8, length: usize) {
    std::panic::set_hook(Box::new(|info| {
        let text = info.to_string();
        unsafe { crashed(text.as_ptr(), text.len()) }
    }));
    let request = unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(request, length)) };
    let response = match serde_json::from_slice(&request) {
        Ok(request) => SESSION.with_borrow_mut(|session| session.handle(request)),
        Err(error) => Response::Error {
            error: error.to_string(),
        },
    };
    let response = serde_json::to_vec(&response).expect("responses can be serialized");
    unsafe { respond(response.as_ptr(), response.len()) }
}

struct Page;

impl Host for Page {
    fn flac(&self) -> io::Result<impl MediaSource + 'static> {
        Ok(PageFile::new(FLAC))
    }

    fn cue(&self) -> io::Result<Vec<u8>> {
        let mut bytes = vec![];
        PageFile::new(CUE).read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        unsafe { write(bytes.as_ptr(), bytes.len()) };
        Ok(())
    }
}

/// A file that the user gave to the page.
struct PageFile {
    file: u32,
    size: u64,
    /// The position in the file of what's read next.
    position: u64,
    buffer: Vec<u8>,
    /// The position in the file of the buffer.
    buffer_position: u64,
}

impl PageFile {
    fn new(file: u32) -> Self {
        Self {
            file,
            size: unsafe { size(file) } as u64,
            position: 0,
            buffer: vec![],
            buffer_position: 0,
        }
    }

    fn buffered(&self) -> &[u8] {
        self.position
            .checked_sub(self.buffer_position)
            .and_then(|start| self.buffer.get(usize::try_from(start).ok()?..))
            .unwrap_or_default()
    }
}

impl Read for PageFile {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        if self.buffered().is_empty() && self.position < self.size {
            self.buffer.resize(BUFFER_SIZE, 0);
            self.buffer_position = self.position;
            let (start, length) = (self.buffer.as_mut_ptr(), self.buffer.len());
            let count = unsafe { read(self.file, self.position as f64, start, length) };
            let count = usize::try_from(count);
            self.buffer.truncate(count.unwrap_or(0));
            if count.is_err() {
                return Err(io::Error::other(
                    "the browser can't read the file, maybe it was moved or changed",
                ));
            }
        }
        let count = self.buffered().read(to)?;
        self.position += count as u64;
        Ok(count)
    }
}

impl Seek for PageFile {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let position = match to {
            SeekFrom::Start(position) => Some(position),
            SeekFrom::End(offset) => self.size.checked_add_signed(offset),
            SeekFrom::Current(offset) => self.position.checked_add_signed(offset),
        };
        self.position = position.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.position)
    }
}

impl MediaSource for PageFile {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.size)
    }
}
