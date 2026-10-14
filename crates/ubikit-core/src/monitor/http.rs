// SPDX-License-Identifier: GPL-3.0-or-later
//! The minimal HTTP/1.1 the speed test needs (§4.10): a request builder and
//! an incremental response reader that counts body bytes without keeping
//! them. Status line, ≤ 16 KiB of headers, 1xx skipped; framing by
//! Content-Length, chunked (only data bytes count) or connection close.

pub const MAX_HEAD: usize = 16 * 1024;

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum HttpError {
    #[error("timed out")]
    Timeout,
    #[error("cannot connect: {0}")]
    Connect(String),
    #[error("TLS: {0}")]
    Tls(String),
    #[error("I/O: {0}")]
    Io(String),
    #[error("malformed response: {0}")]
    Protocol(String),
    #[error("HTTP status {0}")]
    Status(u16),
    #[error("cancelled")]
    Cancelled,
}

/// Host, User-Agent, Accept and keep-alive only: no cookies, no identity.
pub fn request(
    method: &str,
    path: &str,
    host: &str,
    user_agent: &str,
    body: Option<(&str, u64)>,
) -> String {
    let mut r = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: {user_agent}\r\nAccept: */*\r\nConnection: keep-alive\r\n"
    );
    if let Some((content_type, length)) = body {
        r.push_str(&format!(
            "Content-Type: {content_type}\r\nContent-Length: {length}\r\n"
        ));
    }
    r.push_str("\r\n");
    r
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framing {
    Length(u64),
    Chunked,
    UntilClose,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    pub status: u16,
    pub framing: Framing,
    /// `Connection: close` (or HTTP/1.0 without keep-alive).
    pub close: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    /// The final (non-1xx) head, on the feed that completed it.
    pub head: Option<Head>,
    /// Body bytes consumed by this call.
    pub body: u64,
    /// The response ended during this call.
    pub complete: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Head,
    Data(u64),
    UntilClose,
    ChunkSize,
    ChunkData(u64),
    ChunkEnd,
    Trailer,
    Done,
}

#[derive(Debug)]
pub struct ResponseReader {
    state: State,
    buf: Vec<u8>,
    head: Option<Head>,
    body: u64,
}

impl Default for ResponseReader {
    fn default() -> Self {
        Self::new()
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn protocol(what: &str) -> HttpError {
    HttpError::Protocol(what.to_string())
}

fn parse_head(bytes: &[u8]) -> Result<Head, HttpError> {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let mut parts = status_line.splitn(3, ' ');
    let version = parts.next().unwrap_or_default();
    if !version.starts_with("HTTP/1.") {
        return Err(protocol("not an HTTP/1.x status line"));
    }
    let status: u16 = parts
        .next()
        .and_then(|s| s.parse().ok())
        .filter(|s| (100..600).contains(s))
        .ok_or_else(|| protocol("bad status code"))?;
    let (mut length, mut chunked, mut close) = (None, false, version == "HTTP/1.0");
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "content-length" => {
                length = Some(
                    value
                        .parse::<u64>()
                        .map_err(|_| protocol("bad Content-Length"))?,
                )
            }
            "transfer-encoding" => chunked |= value.to_ascii_lowercase().contains("chunked"),
            "connection" => {
                let v = value.to_ascii_lowercase();
                close = v.contains("close") || (close && !v.contains("keep-alive"));
            }
            _ => {}
        }
    }
    let framing = if (100..200).contains(&status) || status == 204 || status == 304 {
        Framing::Length(0)
    } else if chunked {
        Framing::Chunked
    } else if let Some(n) = length {
        Framing::Length(n)
    } else {
        Framing::UntilClose
    };
    Ok(Head {
        status,
        framing,
        close,
    })
}

impl ResponseReader {
    pub fn new() -> Self {
        ResponseReader {
            state: State::Head,
            buf: Vec::new(),
            head: None,
            body: 0,
        }
    }

    pub fn head(&self) -> Option<&Head> {
        self.head.as_ref()
    }

    pub fn body_bytes(&self) -> u64 {
        self.body
    }

    pub fn is_complete(&self) -> bool {
        self.state == State::Done
    }

    fn take_line(&mut self) -> Result<Option<String>, HttpError> {
        match find(&self.buf, b"\r\n") {
            Some(end) => {
                let line = String::from_utf8_lossy(&self.buf[..end]).into_owned();
                self.buf.drain(..end + 2);
                Ok(Some(line))
            }
            None if self.buf.len() > MAX_HEAD => Err(protocol("line too long")),
            None => Ok(None),
        }
    }

    fn consume(&mut self, left: u64, p: &mut Progress) -> u64 {
        let take = (self.buf.len() as u64).min(left);
        self.buf.drain(..take as usize);
        p.body += take;
        self.body += take;
        left - take
    }

    pub fn feed(&mut self, data: &[u8]) -> Result<Progress, HttpError> {
        self.buf.extend_from_slice(data);
        let mut p = Progress::default();
        loop {
            match self.state {
                State::Done => {
                    self.buf.clear();
                    return Ok(p);
                }
                State::Head => {
                    let Some(end) = find(&self.buf, b"\r\n\r\n") else {
                        if self.buf.len() > MAX_HEAD {
                            return Err(protocol("header too large"));
                        }
                        if self.buf.len() >= 8 && !self.buf.starts_with(b"HTTP/1.") {
                            return Err(protocol("not an HTTP/1.x response"));
                        }
                        return Ok(p);
                    };
                    if end > MAX_HEAD {
                        return Err(protocol("header too large"));
                    }
                    let head = parse_head(&self.buf[..end])?;
                    self.buf.drain(..end + 4);
                    if (100..200).contains(&head.status) {
                        continue;
                    }
                    self.state = match head.framing {
                        Framing::Length(0) => State::Done,
                        Framing::Length(n) => State::Data(n),
                        Framing::Chunked => State::ChunkSize,
                        Framing::UntilClose => State::UntilClose,
                    };
                    if self.state == State::Done {
                        p.complete = true;
                    }
                    self.head = Some(head.clone());
                    p.head = Some(head);
                }
                State::Data(left) => {
                    if self.buf.is_empty() {
                        return Ok(p);
                    }
                    let left = self.consume(left, &mut p);
                    if left == 0 {
                        self.state = State::Done;
                        p.complete = true;
                    } else {
                        self.state = State::Data(left);
                    }
                }
                State::UntilClose => {
                    self.consume(u64::MAX, &mut p);
                    return Ok(p);
                }
                State::ChunkSize => {
                    let Some(line) = self.take_line()? else {
                        return Ok(p);
                    };
                    let size = line.split(';').next().unwrap_or_default().trim();
                    let n =
                        u64::from_str_radix(size, 16).map_err(|_| protocol("bad chunk size"))?;
                    self.state = if n == 0 {
                        State::Trailer
                    } else {
                        State::ChunkData(n)
                    };
                }
                State::ChunkData(left) => {
                    if self.buf.is_empty() {
                        return Ok(p);
                    }
                    let left = self.consume(left, &mut p);
                    self.state = if left == 0 {
                        State::ChunkEnd
                    } else {
                        State::ChunkData(left)
                    };
                }
                State::ChunkEnd => {
                    if self.buf.len() < 2 {
                        return Ok(p);
                    }
                    if &self.buf[..2] != b"\r\n" {
                        return Err(protocol("missing CRLF after chunk"));
                    }
                    self.buf.drain(..2);
                    self.state = State::ChunkSize;
                }
                State::Trailer => {
                    let Some(line) = self.take_line()? else {
                        return Ok(p);
                    };
                    if line.is_empty() {
                        self.state = State::Done;
                        p.complete = true;
                    }
                }
            }
        }
    }

    /// The peer closed the connection.
    pub fn eof(&mut self) -> Result<Progress, HttpError> {
        match self.state {
            State::UntilClose => {
                self.state = State::Done;
                Ok(Progress {
                    head: None,
                    body: 0,
                    complete: true,
                })
            }
            State::Done => Ok(Progress::default()),
            _ => Err(protocol("connection closed before the response ended")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_carry_only_the_documented_headers() {
        assert_eq!(
            request("GET", "/__down?bytes=0", "speed.cloudflare.com", "Ubikit/0.1.0", None),
            "GET /__down?bytes=0 HTTP/1.1\r\nHost: speed.cloudflare.com\r\nUser-Agent: Ubikit/0.1.0\r\n\
Accept: */*\r\nConnection: keep-alive\r\n\r\n"
        );
        let up = request(
            "POST",
            "/__up",
            "h",
            "U",
            Some(("application/octet-stream", 100)),
        );
        assert!(
            up.ends_with("Content-Type: application/octet-stream\r\nContent-Length: 100\r\n\r\n")
        );
    }

    #[test]
    fn content_length_body_is_counted_without_headers() {
        let mut r = ResponseReader::new();
        let p = r
            .feed(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nX: y\r\n\r\n12345")
            .unwrap();
        assert_eq!(
            p.head.as_ref().map(|h| (h.status, h.framing)),
            Some((200, Framing::Length(10)))
        );
        assert_eq!((p.body, p.complete), (5, false));
        let p = r.feed(b"67890").unwrap();
        assert_eq!((p.head, p.body, p.complete), (None, 5, true));
        assert_eq!(r.body_bytes(), 10);
        assert!(r.is_complete());
    }

    #[test]
    fn empty_bodies_complete_at_the_head() {
        let mut r = ResponseReader::new();
        let p = r
            .feed(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
        assert!(p.complete && p.body == 0);
        let mut nc = ResponseReader::new();
        assert!(
            nc.feed(b"HTTP/1.1 204 No Content\r\n\r\n")
                .unwrap()
                .complete
        );
    }

    #[test]
    fn chunked_counts_only_data_and_survives_splits() {
        let wire = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4;ext=1\r\nWiki\r\n6\r\npedia \r\n0\r\nTrailer: x\r\n\r\n";
        // Byte by byte, the worst split.
        let mut r = ResponseReader::new();
        let mut body = 0;
        let mut complete = false;
        for b in wire.iter() {
            let p = r.feed(std::slice::from_ref(b)).unwrap();
            body += p.body;
            complete |= p.complete;
        }
        assert_eq!((body, complete), (10, true));
        assert_eq!(r.head().unwrap().framing, Framing::Chunked);
    }

    #[test]
    fn interim_responses_are_skipped() {
        let mut r = ResponseReader::new();
        let p = r
            .feed(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
            .unwrap();
        assert_eq!(p.head.unwrap().status, 200);
        assert!(p.complete);
    }

    #[test]
    fn until_close_ends_at_eof_and_early_eof_fails() {
        let mut r = ResponseReader::new();
        let p = r
            .feed(b"HTTP/1.0 200 OK\r\nConnection: close\r\n\r\nabc")
            .unwrap();
        assert_eq!((p.body, p.complete), (3, false));
        assert!(p.head.unwrap().close);
        assert!(r.eof().unwrap().complete);
        let mut short = ResponseReader::new();
        short
            .feed(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc")
            .unwrap();
        assert!(matches!(short.eof(), Err(HttpError::Protocol(_))));
    }

    #[test]
    fn error_statuses_are_reported_not_hidden() {
        let mut r = ResponseReader::new();
        let p = r
            .feed(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 4\r\n\r\nbusy")
            .unwrap();
        assert_eq!(p.head.unwrap().status, 503);
    }

    #[test]
    fn garbage_and_huge_heads_are_errors() {
        let mut r = ResponseReader::new();
        assert!(matches!(
            r.feed(b"SSH-2.0-OpenSSH\r\n\r\n"),
            Err(HttpError::Protocol(_))
        ));
        let mut big = ResponseReader::new();
        let mut head = b"HTTP/1.1 200 OK\r\n".to_vec();
        head.extend(std::iter::repeat_n(b'a', MAX_HEAD + 1));
        assert!(matches!(big.feed(&head), Err(HttpError::Protocol(_))));
        let mut bad_chunk = ResponseReader::new();
        assert!(bad_chunk
            .feed(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n")
            .is_err());
    }
}
