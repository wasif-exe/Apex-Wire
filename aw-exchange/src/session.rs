use crate::soupbintcp::{encode_client_heartbeat, SoupLoginRequest};
use core::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionState {
    Disconnected,
    Connecting,
    LoggedIn,
    ActiveTrading,
    ResendRequested,
    Terminated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderStatus {
    None,
    PendingNew,
    Live,
    PendingCancel,
    Filled,
    Canceled,
    Rejected,
}

#[repr(C, align(64))]
#[derive(Clone, Copy, Debug)]
pub struct LiveOrderSlot {
    pub order_token: u64,
    pub locate_id: u16,
    pub side: u8,
    pub status: OrderStatus,
    pub price: u32,
    pub original_qty: u32,
    pub filled_qty: u32,
    pub leaves_qty: u32,
    pub submit_tsc: u64,
    pub ack_tsc: u64,
    pub _pad: [u8; 12],
}

impl LiveOrderSlot {
    pub const fn empty() -> Self {
        Self {
            order_token: 0,
            locate_id: 0,
            side: 0,
            status: OrderStatus::None,
            price: 0,
            original_qty: 0,
            filled_qty: 0,
            leaves_qty: 0,
            submit_tsc: 0,
            ack_tsc: 0,
            _pad: [0u8; 12],
        }
    }
}

pub struct OrderTracker<const CAPACITY: usize> {
    orders: [LiveOrderSlot; CAPACITY],
    token_generator: AtomicU64,
}

impl<const CAPACITY: usize> OrderTracker<CAPACITY> {
    pub fn new(token_prefix: u64) -> Self {
        Self {
            orders: [LiveOrderSlot::empty(); CAPACITY],
            token_generator: AtomicU64::new(token_prefix * 100_000_000),
        }
    }

    #[inline(always)]
    pub fn next_token(&self) -> u64 {
        self.token_generator.fetch_add(1, Ordering::Relaxed)
    }

    #[inline(always)]
    pub fn register_outbound_order(
        &mut self,
        token: u64,
        locate_id: u16,
        side: u8,
        price: u32,
        qty: u32,
        tsc: u64,
    ) {
        let idx = (token as usize) % CAPACITY;
        self.orders[idx] = LiveOrderSlot {
            order_token: token,
            locate_id,
            side,
            status: OrderStatus::PendingNew,
            price,
            original_qty: qty,
            filled_qty: 0,
            leaves_qty: qty,
            submit_tsc: tsc,
            ack_tsc: 0,
            _pad: [0u8; 12],
        };
    }

    #[inline(always)]
    pub fn on_order_accepted(&mut self, token: u64, ack_tsc: u64) -> Option<&mut LiveOrderSlot> {
        let idx = (token as usize) % CAPACITY;
        let slot = &mut self.orders[idx];
        if slot.order_token == token {
            slot.status = OrderStatus::Live;
            slot.ack_tsc = ack_tsc;
            Some(slot)
        } else {
            None
        }
    }

    #[inline(always)]
    pub fn on_order_executed(&mut self, token: u64, exec_qty: u32) -> Option<&mut LiveOrderSlot> {
        let idx = (token as usize) % CAPACITY;
        let slot = &mut self.orders[idx];
        if slot.order_token == token {
            slot.filled_qty = slot.filled_qty.saturating_add(exec_qty);
            slot.leaves_qty = slot.leaves_qty.saturating_sub(exec_qty);
            if slot.leaves_qty == 0 {
                slot.status = OrderStatus::Filled;
            }
            Some(slot)
        } else {
            None
        }
    }

    #[inline(always)]
    pub fn on_order_canceled(&mut self, token: u64) -> Option<&mut LiveOrderSlot> {
        let idx = (token as usize) % CAPACITY;
        let slot = &mut self.orders[idx];
        if slot.order_token == token {
            slot.status = OrderStatus::Canceled;
            slot.leaves_qty = 0;
            Some(slot)
        } else {
            None
        }
    }

    #[inline(always)]
    pub fn get(&self, token: u64) -> Option<&LiveOrderSlot> {
        let idx = (token as usize) % CAPACITY;
        let slot = &self.orders[idx];
        if slot.order_token == token {
            Some(slot)
        } else {
            None
        }
    }
}

pub struct SoupSessionManager {
    pub state: SessionState,
    pub username: [u8; 6],
    pub password: [u8; 10],
    pub session_id: [u8; 10],
    pub next_rx_seq: u64,
    pub next_tx_seq: u64,
    pub last_tx_tsc: u64,
    pub last_rx_tsc: u64,
    pub heartbeat_interval_tsc: u64,
}

impl SoupSessionManager {
    pub fn new(
        username: &[u8; 6],
        password: &[u8; 10],
        session_id: &[u8; 10],
        tsc_freq_hz: u64,
    ) -> Self {
        Self {
            state: SessionState::Disconnected,
            username: *username,
            password: *password,
            session_id: *session_id,
            next_rx_seq: 1,
            next_tx_seq: 1,
            last_tx_tsc: 0,
            last_rx_tsc: 0,
            heartbeat_interval_tsc: tsc_freq_hz,
        }
    }

    #[inline(always)]
    pub fn build_login_frame(&mut self, buf: &mut [u8; 49], tsc: u64) -> usize {
        let mut seq_buf = [b'0'; 20];
        let mut temp = self.next_rx_seq;
        let mut idx = 19;
        while idx > 0 && temp > 0 {
            seq_buf[idx] = b'0' + (temp % 10) as u8;
            temp /= 10;
            idx -= 1;
        }

        let req = SoupLoginRequest {
            username: self.username,
            password: self.password,
            requested_session: self.session_id,
            requested_sequence_number: seq_buf,
        };

        let len = req.encode(buf);
        self.state = SessionState::Connecting;
        self.last_tx_tsc = tsc;
        len
    }

    #[inline(always)]
    pub fn build_heartbeat_if_due(&mut self, buf: &mut [u8; 3], tsc: u64) -> Option<usize> {
        if matches!(self.state, SessionState::LoggedIn | SessionState::ActiveTrading)
            && tsc.saturating_sub(self.last_tx_tsc) >= self.heartbeat_interval_tsc
        {
            let len = encode_client_heartbeat(buf);
            self.last_tx_tsc = tsc;
            Some(len)
        } else {
            None
        }
    }

    #[inline(always)]
    pub fn on_login_accepted(&mut self, session_id: &[u8; 10], next_seq: u64, tsc: u64) {
        self.session_id = *session_id;
        self.next_rx_seq = next_seq;
        self.state = SessionState::ActiveTrading;
        self.last_rx_tsc = tsc;
    }

    #[inline(always)]
    pub fn on_login_rejected(&mut self, _reject_code: u8) {
        self.state = SessionState::Terminated;
    }

    #[inline(always)]
    pub fn on_sequenced_packet(&mut self, tsc: u64) {
        self.next_rx_seq += 1;
        self.last_rx_tsc = tsc;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_order_tracker() {
        let mut tracker = OrderTracker::<1024>::new(1);
        let token = tracker.next_token();
        assert_eq!(token, 100_000_000);

        tracker.register_outbound_order(token, 42, b'B', 15000, 200, 1000);
        assert_eq!(tracker.get(token).unwrap().status, OrderStatus::PendingNew);

        tracker.on_order_accepted(token, 1100);
        assert_eq!(tracker.get(token).unwrap().status, OrderStatus::Live);
        assert_eq!(tracker.get(token).unwrap().ack_tsc, 1100);

        tracker.on_order_executed(token, 100);
        assert_eq!(tracker.get(token).unwrap().status, OrderStatus::Live);
        assert_eq!(tracker.get(token).unwrap().filled_qty, 100);
        assert_eq!(tracker.get(token).unwrap().leaves_qty, 100);

        tracker.on_order_executed(token, 100);
        assert_eq!(tracker.get(token).unwrap().status, OrderStatus::Filled);
        assert_eq!(tracker.get(token).unwrap().leaves_qty, 0);
    }

    #[test]
    fn test_soup_session_lifecycle() {
        let mut session = SoupSessionManager::new(
            b"DEMUSR",
            b"DEMPASS123",
            b"SESSION001",
            2_700_000_000,
        );

        let mut buf = [0u8; 49];
        let len = session.build_login_frame(&mut buf, 1000);
        assert_eq!(len, 49);
        assert_eq!(session.state, SessionState::Connecting);

        session.on_login_accepted(b"SESSION001", 1, 1500);
        assert_eq!(session.state, SessionState::ActiveTrading);

        let mut hb_buf = [0u8; 3];
        let hb_res = session.build_heartbeat_if_due(&mut hb_buf, 1500 + 2_800_000_000);
        assert!(hb_res.is_some());
    }
}
