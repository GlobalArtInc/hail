use std::io;

use tokio::io::{AsyncBufRead, AsyncBufReadExt};
use zeroize::{Zeroize, Zeroizing};

pub const MAX_LINE_BYTES: usize = 64 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    Complete(Zeroizing<Vec<u8>>),
    TooLong,
    Eof,
}

pub struct LineReader<R> {
    reader: R,
    buffer: Zeroizing<Vec<u8>>,
    discarding: bool,
}

fn absorb(buffer: &mut Zeroizing<Vec<u8>>, discarding: &mut bool, data: &[u8]) {
    if *discarding {
        return;
    }
    if buffer.len() + data.len() > MAX_LINE_BYTES {
        *discarding = true;
        buffer.zeroize();
        buffer.clear();
    } else {
        buffer.extend_from_slice(data);
    }
}

impl<R: AsyncBufRead + Unpin> LineReader<R> {
    pub fn new(reader: R) -> LineReader<R> {
        LineReader {
            reader,
            buffer: Zeroizing::new(Vec::new()),
            discarding: false,
        }
    }

    fn take(&mut self) -> Line {
        let mut line = std::mem::take(&mut *self.buffer);
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        Line::Complete(Zeroizing::new(line))
    }

    pub async fn next_line(&mut self) -> io::Result<Line> {
        loop {
            let available = self.reader.fill_buf().await?;
            let empty = available.is_empty();
            let newline = available.iter().position(|byte| *byte == b'\n');
            let used = newline.map_or(available.len(), |at| at + 1);
            absorb(
                &mut self.buffer,
                &mut self.discarding,
                &available[..newline.unwrap_or(available.len())],
            );
            self.reader.consume(used);
            if empty {
                if self.discarding {
                    self.discarding = false;
                    return Ok(Line::TooLong);
                }
                if self.buffer.is_empty() {
                    return Ok(Line::Eof);
                }
                return Ok(self.take());
            }
            if newline.is_some() {
                if self.discarding {
                    self.discarding = false;
                    return Ok(Line::TooLong);
                }
                return Ok(self.take());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(input: Vec<u8>) -> LineReader<io::Cursor<Vec<u8>>> {
        LineReader::new(io::Cursor::new(input))
    }

    fn complete(text: &str) -> Line {
        Line::Complete(Zeroizing::new(text.as_bytes().to_vec()))
    }

    #[tokio::test]
    async fn lines_split_on_newline_and_the_last_one_may_lack_it() {
        let mut reader = lines(b"one\r\ntwo\n\nthree".to_vec());
        assert_eq!(reader.next_line().await.unwrap(), complete("one"));
        assert_eq!(reader.next_line().await.unwrap(), complete("two"));
        assert_eq!(reader.next_line().await.unwrap(), complete(""));
        assert_eq!(reader.next_line().await.unwrap(), complete("three"));
        assert_eq!(reader.next_line().await.unwrap(), Line::Eof);
    }

    #[tokio::test]
    async fn an_oversized_line_is_skipped_and_the_next_one_is_read() {
        let mut input = vec![b'x'; MAX_LINE_BYTES + 1];
        input.extend_from_slice(b"\nok\n");
        input.extend(vec![b'y'; MAX_LINE_BYTES * 3]);
        let mut reader = lines(input);
        assert_eq!(reader.next_line().await.unwrap(), Line::TooLong);
        assert_eq!(reader.next_line().await.unwrap(), complete("ok"));
        assert_eq!(reader.next_line().await.unwrap(), Line::TooLong);
        assert_eq!(reader.next_line().await.unwrap(), Line::Eof);
    }

    #[tokio::test]
    async fn a_line_of_exactly_the_maximum_is_kept() {
        let mut input = vec![b'x'; MAX_LINE_BYTES];
        input.push(b'\n');
        let mut reader = lines(input);
        match reader.next_line().await.unwrap() {
            Line::Complete(line) => assert_eq!(line.len(), MAX_LINE_BYTES),
            other => panic!("{other:?}"),
        }
    }
}
