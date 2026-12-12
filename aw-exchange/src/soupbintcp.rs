pub const SOUP_DEBUG: u8 = b'+';
pub const SOUP_LOGIN_REQUEST: u8 = b'L';
pub const SOUP_LOGIN_ACCEPTED: u8 = b'A';
pub const SOUP_LOGIN_REJECTED: u8 = b'J';
pub const SOUP_SEQUENCED_DATA: u8 = b'S';
pub const SOUP_SERVER_HEARTBEAT: u8 = b'H';
pub const SOUP_END_OF_SESSION: u8 = b'Z';
pub const SOUP_UNSEQUENCED_DATA: u8 = b'U';
pub const SOUP_CLIENT_HEARTBEAT: u8 = b'R';
pub const SOUP_LOGOUT_REQUEST: u8 = b'O';

pub const REJECT_NOT_AUTHORIZED: u8 = b'A';
pub const REJECT_SESSION_UNAVAILABLE: u8 = b'S';

#[repr(C, align(64))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoupLoginRequest {
    pub username: [u8; 6],
    pub password: [u8; 10],
    pub requested_session: [u8; 10],
    pub requested_sequence_number: [u8; 20],
}

impl Default for SoupLoginRequest {
    #[inline(always)]
    fn default() -> Self {
        Self {
            username: [b' '; 6],
            password: [b' '; 10],
            requested_session: [b' '; 10],
            requested_sequence_number: *b"00000000000000000001",
        }
    }
}

impl SoupLoginRequest {
    pub const PAYLOAD_SIZE: usize = 46;

    #[inline(always)]
    pub fn encode(&self, buf: &mut [u8]) -> usize {
        let total = 2 + 1 + Self::PAYLOAD_SIZE;
        if buf.len() < total {
            return 0;
        }
        let len = (1 + Self::PAYLOAD_SIZE) as u16;
        buf[0..2].copy_from_slice(&len.to_be_bytes());
        buf[2] = SOUP_LOGIN_REQUEST;
        buf[3..9].copy_from_slice(&self.username);
        buf[9..19].copy_from_slice(&self.password);
        buf[19..29].copy_from_slice(&self.requested_session);
        buf[29..49].copy_from_slice(&self.requested_sequence_number);
        total
    }
}

#[inline(always)]
pub fn encode_client_heartbeat(buf: &mut [u8]) -> usize {
    if buf.len() < 3 {
        return 0;
    }
    buf[0..2].copy_from_slice(&1u16.to_be_bytes());
    buf[2] = SOUP_CLIENT_HEARTBEAT;
    3
}

#[inline(always)]
pub fn encode_logout_request(buf: &mut [u8]) -> usize {
    if buf.len() < 3 {
        return 0;
    }
    buf[0..2].copy_from_slice(&1u16.to_be_bytes());
    buf[2] = SOUP_LOGOUT_REQUEST;
    3
}

#[inline(always)]
pub fn encode_unsequenced_packet(payload: &[u8], buf: &mut [u8]) -> usize {
    let total = 2 + 1 + payload.len();
    if buf.len() < total {
        return 0;
    }
    let len = (1 + payload.len()) as u16;
    buf[0..2].copy_from_slice(&len.to_be_bytes());
    buf[2] = SOUP_UNSEQUENCED_DATA;
    buf[3..total].copy_from_slice(payload);
    total
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoupInbound<'a> {
    Debug { text: &'a [u8] },
    LoginAccepted { session: [u8; 10], sequence_number: [u8; 20] },
    LoginRejected { reject_code: u8 },
    SequencedData { payload: &'a [u8] },
    ServerHeartbeat,
    EndOfSession,
    UnsequencedData { payload: &'a [u8] },
    Unknown { msg_type: u8, len: u16 },
}

#[inline(always)]
pub fn parse_soup_inbound(buf: &[u8]) -> Option<(SoupInbound<'_>, usize)> {
    if buf.len() < 2 {
        return None;
    }
    let msg_len = u16::from_be_bytes([buf[0], buf[1]]) as usize;
    let total = 2 + msg_len;
    if buf.len() < total || msg_len < 1 {
        return None;
    }
    let msg_type = buf[2];
    let payload = &buf[3..total];
    let result = match msg_type {
        SOUP_DEBUG => SoupInbound::Debug { text: payload },
        SOUP_LOGIN_ACCEPTED if payload.len() >= 30 => {
            let mut session = [0u8; 10];
            let mut seq = [0u8; 20];
            session.copy_from_slice(&payload[0..10]);
            seq.copy_from_slice(&payload[10..30]);
            SoupInbound::LoginAccepted {
                session,
                sequence_number: seq,
            }
        }
        SOUP_LOGIN_REJECTED if !payload.is_empty() => {
            SoupInbound::LoginRejected { reject_code: payload[0] }
        }
        SOUP_SEQUENCED_DATA => SoupInbound::SequencedData { payload },
        SOUP_SERVER_HEARTBEAT => SoupInbound::ServerHeartbeat,
        SOUP_END_OF_SESSION => SoupInbound::EndOfSession,
        SOUP_UNSEQUENCED_DATA => SoupInbound::UnsequencedData { payload },
        _ => SoupInbound::Unknown {
            msg_type,
            len: msg_len as u16,
        },
    };
    Some((result, total))
}

pub struct SoupFramer {
    buf: Vec<u8>,
    read_pos: usize,
    write_pos: usize,
}

impl SoupFramer {
    pub fn new(capacity: usize) -> Self {
        Self {
            buf: vec![0u8; capacity],
            read_pos: 0,
            write_pos: 0,
        }
    }

    #[inline(always)]
    pub fn write_buf(&mut self) -> &mut [u8] {
        &mut self.buf[self.write_pos..]
    }

    #[inline(always)]
    pub fn advance_write(&mut self, n: usize) {
        self.write_pos += n;
    }

    #[inline(always)]
    pub fn next_message(&mut self) -> Option<(SoupInbound<'_>, usize)> {
        if self.write_pos - self.read_pos < 2 {
            return None;
        }
        let (msg, consumed) = parse_soup_inbound(&self.buf[self.read_pos..self.write_pos])?;
        self.read_pos += consumed;
        if self.read_pos == self.write_pos {
            self.read_pos = 0;
            self.write_pos = 0;
        }
        Some((msg, consumed))
    }

    pub fn compact(&mut self) {
        if self.read_pos > 0 {
            let remaining = self.write_pos - self.read_pos;
            self.buf.copy_within(self.read_pos..self.write_pos, 0);
            self.read_pos = 0;
            self.write_pos = remaining;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encode_login_request() {
        let mut buf = [0u8; 64];
        let req = SoupLoginRequest {
            username: *b"USER01",
            password: *b"PASS123456",
            requested_session: *b"SESSION001",
            requested_sequence_number: *b"00000000000000000001",
        };
        let n = req.encode(&mut buf);
        assert_eq!(n, 49);
        assert_eq!(u16::from_be_bytes([buf[0], buf[1]]), 47);
        assert_eq!(buf[2], SOUP_LOGIN_REQUEST);
        assert_eq!(&buf[3..9], b"USER01");
        assert_eq!(&buf[9..19], b"PASS123456");
        assert_eq!(&buf[19..29], b"SESSION001");
        assert_eq!(&buf[29..49], b"00000000000000000001");
    }

    #[test]
    fn test_encode_client_heartbeat() {
        let mut buf = [0u8; 16];
        let n = encode_client_heartbeat(&mut buf);
        assert_eq!(n, 3);
        assert_eq!(u16::from_be_bytes([buf[0], buf[1]]), 1);
        assert_eq!(buf[2], SOUP_CLIENT_HEARTBEAT);
    }

    #[test]
    fn test_encode_unsequenced_packet() {
        let mut buf = [0u8; 32];
        let payload = b"HELLO OUCH";
        let n = encode_unsequenced_packet(payload, &mut buf);
        assert_eq!(n, 13);
        assert_eq!(u16::from_be_bytes([buf[0], buf[1]]), 11);
        assert_eq!(buf[2], SOUP_UNSEQUENCED_DATA);
        assert_eq!(&buf[3..13], b"HELLO OUCH");
    }

    #[test]
    fn test_parse_login_accepted() {
        let mut wire = vec![0u8; 2 + 1 + 30];
        let len: u16 = 31;
        wire[0..2].copy_from_slice(&len.to_be_bytes());
        wire[2] = SOUP_LOGIN_ACCEPTED;
        wire[3..13].copy_from_slice(b"SESSION001");
        wire[13..33].copy_from_slice(b"00000000000000000042");
        let (msg, consumed) = parse_soup_inbound(&wire).unwrap();
        assert_eq!(consumed, 33);
        match msg {
            SoupInbound::LoginAccepted { session, sequence_number } => {
                assert_eq!(&session, b"SESSION001");
                assert_eq!(&sequence_number, b"00000000000000000042");
            }
            _ => panic!("expected LoginAccepted"),
        }
    }

    #[test]
    fn test_soup_framer() {
        let mut framer = SoupFramer::new(1024);
        let mut wire = [0u8; 3];
        encode_client_heartbeat(&mut wire);
        let w = framer.write_buf();
        w[..3].copy_from_slice(&wire);
        framer.advance_write(3);
        let (msg, consumed) = framer.next_message().unwrap();
        assert_eq!(consumed, 3);
        assert_eq!(msg, SoupInbound::ServerHeartbeat.into_unknown_or_match(SOUP_CLIENT_HEARTBEAT));
    }
}

#[cfg(test)]
impl<'a> SoupInbound<'a> {
    fn into_unknown_or_match(self, expected_type: u8) -> Self {
        match expected_type {
            SOUP_CLIENT_HEARTBEAT => SoupInbound::Unknown { msg_type: SOUP_CLIENT_HEARTBEAT, len: 1 },
            _ => self,
        }
    }
}
