use aw_exchange::order::Side;

pub const MAX_LOCATES: usize = 65536;
pub const MAX_TOKEN_INDEX: usize = 1_000_000;
pub const EGRESS_RING_CAPACITY: usize = 65536;
pub const EGRESS_RING_MASK: usize = EGRESS_RING_CAPACITY - 1;

#[repr(C, align(64))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DemConfig {
    pub ofi_threshold: i64,
    pub microprice_delta_threshold: f64,
    pub inventory_dampening_factor: f64,
    pub max_position: i32,
    pub default_order_shares: u32,
    pub max_order_shares: u32,
    pub max_collar_bps: u32,
    pub firm_id: [u8; 4],
    pub time_in_force: u32,
    pub _pad: [u8; 16],
}

impl Default for DemConfig {
    fn default() -> Self {
        Self {
            ofi_threshold: 500,
            microprice_delta_threshold: 1.5,
            inventory_dampening_factor: 2.0,
            max_position: 1000,
            default_order_shares: 100,
            max_order_shares: 5000,
            max_collar_bps: 100,
            firm_id: *b"DEM1",
            time_in_force: 0,
            _pad: [0; 16],
        }
    }
}

#[repr(C, align(64))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalAction {
    None = 0,
    EnterBuy = 1,
    EnterSell = 2,
    CancelBid = 3,
    CancelAsk = 4,
}

impl Default for SignalAction {
    fn default() -> Self {
        SignalAction::None
    }
}

#[repr(C, align(128))]
#[derive(Debug, Clone, Copy)]
pub struct LocateState {
    pub best_bid_p: u32,
    pub best_bid_q: u64,
    pub best_ask_p: u32,
    pub best_ask_q: u64,
    pub prev_bid_p: u32,
    pub prev_bid_q: u64,
    pub prev_ask_p: u32,
    pub prev_ask_q: u64,
    pub last_microprice: f64,
    pub prev_microprice: f64,
    pub cumulative_ofi: i64,
    pub ofi_delta: i64,
    pub position: i32,
    pub active_bid_token: u64,
    pub active_ask_token: u64,
    pub active_bid_price: u32,
    pub active_ask_price: u32,
    pub active_bid_shares: u32,
    pub active_ask_shares: u32,
    pub symbol: [u8; 8],
    pub order_seq: u32,
    pub _pad: [u8; 4],
}

impl Default for LocateState {
    fn default() -> Self {
        Self {
            best_bid_p: 0,
            best_bid_q: 0,
            best_ask_p: u32::MAX,
            best_ask_q: 0,
            prev_bid_p: 0,
            prev_bid_q: 0,
            prev_ask_p: u32::MAX,
            prev_ask_q: 0,
            last_microprice: 0.0,
            prev_microprice: 0.0,
            cumulative_ofi: 0,
            ofi_delta: 0,
            position: 0,
            active_bid_token: 0,
            active_ask_token: 0,
            active_bid_price: 0,
            active_ask_price: 0,
            active_bid_shares: 0,
            active_ask_shares: 0,
            symbol: [b' '; 8],
            order_seq: 0,
            _pad: [0; 4],
        }
    }
}

#[repr(C, align(64))]
#[derive(Debug, Clone, Copy)]
pub struct SignalDecision {
    pub action: SignalAction,
    pub locate: u16,
    pub price: u32,
    pub shares: u32,
    pub side: Side,
    pub order_token: u64,
    pub ofi: i64,
    pub microprice: f64,
    pub confidence: u32,
    pub _pad: [u8; 22],
}

impl Default for SignalDecision {
    fn default() -> Self {
        Self {
            action: SignalAction::None,
            locate: 0,
            price: 0,
            shares: 0,
            side: Side::Buy,
            order_token: 0,
            ofi: 0,
            microprice: 0.0,
            confidence: 0,
            _pad: [0; 22],
        }
    }
}

#[repr(C, align(64))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct T2TTelemetry {
    pub itch_timestamp_ns: u64,
    pub cycle_start: u64,
    pub cycle_end: u64,
    pub latency_cycles: u64,
    pub locate: u16,
    pub action: u8,
    pub price: u32,
    pub shares: u32,
    pub order_token: u64,
    pub _pad: [u8; 18],
}

impl Default for T2TTelemetry {
    fn default() -> Self {
        Self {
            itch_timestamp_ns: 0,
            cycle_start: 0,
            cycle_end: 0,
            latency_cycles: 0,
            locate: 0,
            action: 0,
            price: 0,
            shares: 0,
            order_token: 0,
            _pad: [0; 18],
        }
    }
}
