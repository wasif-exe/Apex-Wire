use crate::alpha::evaluate_alpha;
use crate::ouch_simd::{format_cancel_order_simd, format_enter_order_simd, format_order_token, OuchFrameBuffer};
use crate::types::{
    DemConfig, LocateState, SignalAction, T2TTelemetry, EGRESS_RING_CAPACITY,
    EGRESS_RING_MASK, MAX_LOCATES,
};
use aw_core::profile::probes::rdtsc;
use aw_exchange::itch::parse_itch_message;
use aw_exchange::lob::LimitOrderBook;
use aw_exchange::order::{EventKind, MarketEvent, Side};
use aw_exchange::ouch::{SIDE_BUY, SIDE_SELL};

pub struct DemEngine {
    pub config: DemConfig,
    pub locate_states: Vec<LocateState>,
    pub lobs: Vec<Option<LimitOrderBook>>,
    pub egress_ring: Vec<OuchFrameBuffer>,
    pub egress_head: usize,
    pub telemetry_ring: Vec<T2TTelemetry>,
    pub telemetry_head: usize,
    pub total_itch_msgs: u64,
    pub total_signals: u64,
    pub total_orders: u64,
    pub total_cancels: u64,
}

impl DemEngine {
    pub fn new(config: DemConfig) -> Self {
        let mut locate_states = Vec::with_capacity(MAX_LOCATES);
        for _ in 0..MAX_LOCATES {
            locate_states.push(LocateState::default());
        }
        let mut lobs = Vec::with_capacity(MAX_LOCATES);
        for _ in 0..MAX_LOCATES {
            lobs.push(None);
        }
        let mut egress_ring = Vec::with_capacity(EGRESS_RING_CAPACITY);
        for _ in 0..EGRESS_RING_CAPACITY {
            egress_ring.push(OuchFrameBuffer::default());
        }
        let mut telemetry_ring = Vec::with_capacity(EGRESS_RING_CAPACITY);
        for _ in 0..EGRESS_RING_CAPACITY {
            telemetry_ring.push(T2TTelemetry::default());
        }
        Self {
            config,
            locate_states,
            lobs,
            egress_ring,
            egress_head: 0,
            telemetry_ring,
            telemetry_head: 0,
            total_itch_msgs: 0,
            total_signals: 0,
            total_orders: 0,
            total_cancels: 0,
        }
    }

    #[inline(always)]
    pub fn process_itch_raw(&mut self, buf: &[u8], event: &mut MarketEvent) -> Option<T2TTelemetry> {
        self.total_itch_msgs += 1;
        let cycle_start = rdtsc();
        if !parse_itch_message(buf, event) {
            return None;
        }
        self.process_market_event_timed(event, cycle_start)
    }

    #[inline(always)]
    pub fn process_market_event(&mut self, event: &MarketEvent) -> Option<T2TTelemetry> {
        let cycle_start = rdtsc();
        self.process_market_event_timed(event, cycle_start)
    }

    #[inline(always)]
    pub fn process_market_event_timed(
        &mut self,
        event: &MarketEvent,
        cycle_start: u64,
    ) -> Option<T2TTelemetry> {
        let locate = event.stock_locate as usize;
        if locate >= MAX_LOCATES {
            return None;
        }
        match event.kind {
            EventKind::AddOrder
            | EventKind::AddOrderMpid
            | EventKind::OrderExecuted
            | EventKind::OrderExecutedWithPrice
            | EventKind::OrderCancel
            | EventKind::OrderDelete
            | EventKind::OrderReplace => {}
            _ => return None,
        }
        // SAFETY: locate < MAX_LOCATES verified above.
        let lob_slot = unsafe { self.lobs.get_unchecked_mut(locate) };
        if lob_slot.is_none() {
            *lob_slot = Some(LimitOrderBook::new(event.symbol));
            // SAFETY: locate < MAX_LOCATES.
            unsafe {
                self.locate_states.get_unchecked_mut(locate).symbol = event.symbol;
            }
        }
        // SAFETY: lob_slot is guaranteed Some here.
        let lob = unsafe { lob_slot.as_mut().unwrap_unchecked() };
        lob.apply_event(event);
        let bbo = lob.bbo();
        // SAFETY: locate < MAX_LOCATES.
        let state = unsafe { self.locate_states.get_unchecked_mut(locate) };
        state.prev_bid_p = state.best_bid_p;
        state.prev_bid_q = state.best_bid_q;
        state.prev_ask_p = state.best_ask_p;
        state.prev_ask_q = state.best_ask_q;
        state.best_bid_p = bbo.bid_price;
        state.best_bid_q = bbo.bid_shares;
        state.best_ask_p = bbo.ask_price;
        state.best_ask_q = bbo.ask_shares;

        let decision = evaluate_alpha(state, &self.config, locate as u16);
        if decision.action == SignalAction::None {
            return None;
        }
        self.total_signals += 1;

        let mut token_buf = [0u8; 14];
        format_order_token(decision.order_token, &mut token_buf);
        let egress_idx = self.egress_head & EGRESS_RING_MASK;
        // SAFETY: egress_idx < EGRESS_RING_CAPACITY due to mask.
        let frame_slot = unsafe { self.egress_ring.get_unchecked_mut(egress_idx) };
        match decision.action {
            SignalAction::EnterBuy => {
                let len = format_enter_order_simd(
                    &token_buf,
                    SIDE_BUY,
                    decision.shares,
                    &state.symbol,
                    decision.price,
                    self.config.time_in_force,
                    &self.config.firm_id,
                    &mut frame_slot.data,
                );
                frame_slot.len = len;
                self.egress_head = self.egress_head.wrapping_add(1);
                self.total_orders += 1;
            }
            SignalAction::EnterSell => {
                let len = format_enter_order_simd(
                    &token_buf,
                    SIDE_SELL,
                    decision.shares,
                    &state.symbol,
                    decision.price,
                    self.config.time_in_force,
                    &self.config.firm_id,
                    &mut frame_slot.data,
                );
                frame_slot.len = len;
                self.egress_head = self.egress_head.wrapping_add(1);
                self.total_orders += 1;
            }
            SignalAction::CancelBid | SignalAction::CancelAsk => {
                let len = format_cancel_order_simd(
                    &token_buf,
                    decision.shares,
                    &mut frame_slot.data,
                );
                frame_slot.len = len;
                self.egress_head = self.egress_head.wrapping_add(1);
                self.total_cancels += 1;
            }
            SignalAction::None => return None,
        }

        let cycle_end = rdtsc();
        let latency_cycles = cycle_end.saturating_sub(cycle_start);
        let telem = T2TTelemetry {
            itch_timestamp_ns: event.timestamp_ns,
            cycle_start,
            cycle_end,
            latency_cycles,
            locate: locate as u16,
            action: decision.action as u8,
            price: decision.price,
            shares: decision.shares,
            order_token: decision.order_token,
            _pad: [0; 18],
        };
        let telem_idx = self.telemetry_head & EGRESS_RING_MASK;
        // SAFETY: telem_idx < EGRESS_RING_CAPACITY due to mask.
        unsafe {
            *self.telemetry_ring.get_unchecked_mut(telem_idx) = telem;
        }
        self.telemetry_head = self.telemetry_head.wrapping_add(1);
        Some(telem)
    }

    #[inline(always)]
    pub fn on_order_fill(&mut self, locate: u16, side: Side, shares: u32) {
        let loc = locate as usize;
        if loc >= MAX_LOCATES {
            return;
        }
        // SAFETY: loc < MAX_LOCATES.
        let state = unsafe { self.locate_states.get_unchecked_mut(loc) };
        match side {
            Side::Buy => {
                state.position = state.position.saturating_add(shares as i32);
                if state.active_bid_shares <= shares {
                    state.active_bid_token = 0;
                    state.active_bid_price = 0;
                    state.active_bid_shares = 0;
                } else {
                    state.active_bid_shares -= shares;
                }
            }
            Side::Sell => {
                state.position = state.position.saturating_sub(shares as i32);
                if state.active_ask_shares <= shares {
                    state.active_ask_token = 0;
                    state.active_ask_price = 0;
                    state.active_ask_shares = 0;
                } else {
                    state.active_ask_shares -= shares;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_engine_initialization() {
        let cfg = DemConfig::default();
        let engine = DemEngine::new(cfg);
        assert_eq!(engine.locate_states.len(), MAX_LOCATES);
        assert_eq!(engine.lobs.len(), MAX_LOCATES);
        assert_eq!(engine.egress_ring.len(), EGRESS_RING_CAPACITY);
        assert_eq!(engine.telemetry_ring.len(), EGRESS_RING_CAPACITY);
        assert_eq!(engine.egress_head, 0);
        assert_eq!(engine.telemetry_head, 0);
    }

    #[test]
    fn test_engine_process_signal_and_egress() {
        let cfg = DemConfig {
            ofi_threshold: 50,
            microprice_delta_threshold: 0.1,
            inventory_dampening_factor: 1.0,
            max_position: 1000,
            default_order_shares: 100,
            max_order_shares: 500,
            max_collar_bps: 500,
            ..Default::default()
        };
        let mut engine = DemEngine::new(cfg);
        let ev1 = MarketEvent {
            kind: EventKind::AddOrder,
            stock_locate: 1,
            timestamp_ns: 1_000_000,
            order_id: 1001,
            side: Side::Buy,
            shares: 200,
            symbol: *b"AAPL    ",
            price: 1850000,
            ..Default::default()
        };
        let res1 = engine.process_market_event(&ev1);
        assert!(res1.is_none());

        let ev2 = MarketEvent {
            kind: EventKind::AddOrder,
            stock_locate: 1,
            timestamp_ns: 1_001_000,
            order_id: 1002,
            side: Side::Sell,
            shares: 200,
            symbol: *b"AAPL    ",
            price: 1851000,
            ..Default::default()
        };
        let res2 = engine.process_market_event(&ev2);
        assert!(res2.is_none());

        let ev3 = MarketEvent {
            kind: EventKind::AddOrder,
            stock_locate: 1,
            timestamp_ns: 1_002_000,
            order_id: 1003,
            side: Side::Buy,
            shares: 800,
            symbol: *b"AAPL    ",
            price: 1850500,
            ..Default::default()
        };
        let res3 = engine.process_market_event(&ev3);
        assert!(res3.is_some());
        let telem = res3.unwrap();
        assert_eq!(telem.locate, 1);
        assert_eq!(telem.action, SignalAction::EnterBuy as u8);
        assert_eq!(telem.price, 1850500);
        assert_eq!(telem.shares, 100);
        assert_eq!(engine.egress_head, 1);
        assert_eq!(engine.telemetry_head, 1);
        let frame = &engine.egress_ring[0];
        assert_eq!(frame.len, 55);
        assert_eq!(frame.data[2], b'O');
    }
}
