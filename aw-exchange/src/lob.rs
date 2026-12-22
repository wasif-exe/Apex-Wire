use crate::order::{EventKind, MarketEvent, Side};
use aw_core::probes::{self, StageId};
pub const MAX_ORDERS_INDEXED: usize = 65536;
pub const PRICE_SLOTS: usize = 65536;
const BITMAP_WORDS: usize = PRICE_SLOTS / 64;
#[repr(C, align(32))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PriceLevel {
    pub price: u32,
    pub shares: u64,
    pub order_count: u32,
    pub _pad: [u8; 12],
}
#[repr(C, align(64))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Bbo {
    pub bid_price: u32,
    pub bid_shares: u64,
    pub ask_price: u32,
    pub ask_shares: u64,
    pub spread: u32,
}
#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
struct OrderEntry {
    price: u32,
    shares: u32,
    side: Side,
    active: bool,
}
#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
pub struct FlatLevel {
    pub shares: u64,
    pub order_count: u32,
    pub active: bool,
    pub _pad: [u8; 3],
}
pub struct LimitOrderBook {
    pub symbol: [u8; 8],
    pub best_bid_price: u32,
    pub best_bid_shares: u64,
    pub best_ask_price: u32,
    pub best_ask_shares: u64,
    order_map: Vec<OrderEntry>,
    order_map_mask: usize,
    bid_levels: Vec<FlatLevel>,
    ask_levels: Vec<FlatLevel>,
    bid_bitmap: Vec<u64>,
    ask_bitmap: Vec<u64>,
}
impl LimitOrderBook {
    pub fn new(symbol: [u8; 8]) -> Self {
        let cap = MAX_ORDERS_INDEXED;
        Self {
            symbol,
            best_bid_price: 0,
            best_bid_shares: 0,
            best_ask_price: u32::MAX,
            best_ask_shares: 0,
            order_map: vec![OrderEntry::default(); cap],
            order_map_mask: cap - 1,
            bid_levels: vec![FlatLevel::default(); PRICE_SLOTS],
            ask_levels: vec![FlatLevel::default(); PRICE_SLOTS],
            bid_bitmap: vec![0u64; BITMAP_WORDS],
            ask_bitmap: vec![0u64; BITMAP_WORDS],
        }
    }
    #[inline(always)]
    fn slot_idx(price: u32) -> usize {
        (price as usize) & (PRICE_SLOTS - 1)
    }
    #[inline(always)]
    fn bitmap_set(bitmap: &mut [u64], price: u32) {
        let idx = (price as usize) & (PRICE_SLOTS - 1);
        let word_idx = idx >> 6;
        // SAFETY: idx < PRICE_SLOTS, so word_idx < BITMAP_WORDS.
        unsafe {
            *bitmap.get_unchecked_mut(word_idx) |= 1u64 << (idx & 63);
        }
    }
    #[inline(always)]
    fn bitmap_clear(bitmap: &mut [u64], price: u32) {
        let idx = (price as usize) & (PRICE_SLOTS - 1);
        let word_idx = idx >> 6;
        // SAFETY: idx < PRICE_SLOTS, so word_idx < BITMAP_WORDS.
        unsafe {
            *bitmap.get_unchecked_mut(word_idx) &= !(1u64 << (idx & 63));
        }
    }
    #[inline(always)]
    fn find_next_best_bid(bitmap: &[u64], below_price: u32) -> u32 {
        if below_price == 0 {
            return 0;
        }
        let start_idx = ((below_price - 1) as usize) & (PRICE_SLOTS - 1);
        let word_idx = start_idx >> 6;
        let bit_pos = start_idx & 63;
        let mask = (!0u64) >> (63 - bit_pos);
        // SAFETY: word_idx < BITMAP_WORDS.
        let w = unsafe { *bitmap.get_unchecked(word_idx) } & mask;
        if w != 0 {
            let highest = 63 - w.leading_zeros();
            return (word_idx as u32) * 64 + highest;
        }
        let mut wi = word_idx;
        #[cfg(target_arch = "x86_64")]
        {
            while wi >= 8 {
                let base = wi - 8;
                // SAFETY: base + 8 <= BITMAP_WORDS, valid memory within vector.
                let v = unsafe {
                    core::arch::x86_64::_mm512_loadu_si512(
                        bitmap.as_ptr().add(base) as *const core::arch::x86_64::__m512i
                    )
                };
                let mask = unsafe { core::arch::x86_64::_mm512_test_epi64_mask(v, v) };
                if mask != 0 {
                    let word_offset = 7 - (mask.leading_zeros() - 24) as usize;
                    let target_word = base + word_offset;
                    // SAFETY: target_word < BITMAP_WORDS.
                    let val = unsafe { *bitmap.get_unchecked(target_word) };
                    return (target_word as u32) * 64 + (63 - val.leading_zeros());
                }
                wi = base;
            }
        }
        while wi > 0 {
            wi -= 1;
            // SAFETY: wi < BITMAP_WORDS.
            let val = unsafe { *bitmap.get_unchecked(wi) };
            if val != 0 {
                return (wi as u32) * 64 + (63 - val.leading_zeros());
            }
        }
        0
    }
    #[inline(always)]
    fn find_next_best_ask(bitmap: &[u64], above_price: u32) -> u32 {
        if above_price >= PRICE_SLOTS as u32 - 1 {
            return u32::MAX;
        }
        let start_idx = ((above_price + 1) as usize) & (PRICE_SLOTS - 1);
        let word_idx = start_idx >> 6;
        let bit_pos = start_idx & 63;
        let mask = (!0u64) << bit_pos;
        // SAFETY: word_idx < BITMAP_WORDS.
        let w = unsafe { *bitmap.get_unchecked(word_idx) } & mask;
        if w != 0 {
            let lowest = w.trailing_zeros();
            return (word_idx as u32) * 64 + lowest;
        }
        let mut wi = word_idx + 1;
        #[cfg(target_arch = "x86_64")]
        {
            while wi + 8 <= BITMAP_WORDS {
                // SAFETY: wi + 8 <= BITMAP_WORDS, valid memory within vector.
                let v = unsafe {
                    core::arch::x86_64::_mm512_loadu_si512(
                        bitmap.as_ptr().add(wi) as *const core::arch::x86_64::__m512i
                    )
                };
                let mask = unsafe { core::arch::x86_64::_mm512_test_epi64_mask(v, v) };
                if mask != 0 {
                    let word_offset = mask.trailing_zeros() as usize;
                    let target_word = wi + word_offset;
                    // SAFETY: target_word < BITMAP_WORDS.
                    let val = unsafe { *bitmap.get_unchecked(target_word) };
                    return (target_word as u32) * 64 + val.trailing_zeros();
                }
                wi += 8;
            }
        }
        while wi < BITMAP_WORDS {
            // SAFETY: wi < BITMAP_WORDS.
            let val = unsafe { *bitmap.get_unchecked(wi) };
            if val != 0 {
                return (wi as u32) * 64 + val.trailing_zeros();
            }
            wi += 1;
        }
        u32::MAX
    }
    #[inline(always)]
    pub fn bbo(&self) -> Bbo {
        let spread = if self.best_ask_price > self.best_bid_price
            && self.best_bid_price > 0
            && self.best_ask_price < u32::MAX
        {
            self.best_ask_price - self.best_bid_price
        } else {
            0
        };
        Bbo {
            bid_price: self.best_bid_price,
            bid_shares: self.best_bid_shares,
            ask_price: if self.best_ask_price == u32::MAX {
                0
            } else {
                self.best_ask_price
            },
            ask_shares: self.best_ask_shares,
            spread,
        }
    }
    #[inline(always)]
    pub fn apply_event(&mut self, event: &MarketEvent) -> Option<Bbo> {
        let t_begin = probes::stage_begin(StageId::LobUpdate);
        match event.kind {
            EventKind::AddOrder | EventKind::AddOrderMpid => {
                let slot_idx = (event.order_id as usize) & self.order_map_mask;
                // SAFETY: slot_idx < MAX_ORDERS_INDEXED.
                let slot = unsafe { self.order_map.get_unchecked_mut(slot_idx) };
                slot.price = event.price;
                slot.shares = event.shares;
                slot.side = event.side;
                slot.active = true;
                let p_idx = Self::slot_idx(event.price);
                match event.side {
                    Side::Buy => {
                        // SAFETY: p_idx < PRICE_SLOTS.
                        let lvl = unsafe { self.bid_levels.get_unchecked_mut(p_idx) };
                        lvl.shares = lvl.shares.saturating_add(event.shares as u64);
                        lvl.order_count += 1;
                        lvl.active = true;
                        Self::bitmap_set(&mut self.bid_bitmap, event.price);
                        if event.price >= self.best_bid_price {
                            self.best_bid_price = event.price;
                            self.best_bid_shares = lvl.shares;
                        }
                    }
                    Side::Sell => {
                        // SAFETY: p_idx < PRICE_SLOTS.
                        let lvl = unsafe { self.ask_levels.get_unchecked_mut(p_idx) };
                        lvl.shares = lvl.shares.saturating_add(event.shares as u64);
                        lvl.order_count += 1;
                        lvl.active = true;
                        Self::bitmap_set(&mut self.ask_bitmap, event.price);
                        if event.price <= self.best_ask_price {
                            self.best_ask_price = event.price;
                            self.best_ask_shares = lvl.shares;
                        }
                    }
                }
            }
            EventKind::OrderExecuted | EventKind::OrderExecutedWithPrice => {
                let slot_idx = (event.order_id as usize) & self.order_map_mask;
                // SAFETY: slot_idx < MAX_ORDERS_INDEXED.
                let slot = unsafe { self.order_map.get_unchecked_mut(slot_idx) };
                if slot.active {
                    let price = slot.price;
                    let side = slot.side;
                    if slot.shares <= event.shares {
                        slot.active = false;
                    } else {
                        slot.shares -= event.shares;
                    }
                    let p_idx = Self::slot_idx(price);
                    match side {
                        Side::Buy => {
                            // SAFETY: p_idx < PRICE_SLOTS.
                            let lvl = unsafe { self.bid_levels.get_unchecked_mut(p_idx) };
                            lvl.shares = lvl.shares.saturating_sub(event.shares as u64);
                            lvl.order_count = lvl.order_count.saturating_sub(1);
                            if lvl.order_count == 0 {
                                lvl.active = false;
                                Self::bitmap_clear(&mut self.bid_bitmap, price);
                            }
                            if price == self.best_bid_price {
                                if lvl.order_count == 0 {
                                    self.best_bid_price =
                                        Self::find_next_best_bid(&self.bid_bitmap, price);
                                    if self.best_bid_price > 0 {
                                        let ni = Self::slot_idx(self.best_bid_price);
                                        // SAFETY: ni < PRICE_SLOTS.
                                        self.best_bid_shares = unsafe { self.bid_levels.get_unchecked(ni).shares };
                                    } else {
                                        self.best_bid_shares = 0;
                                    }
                                } else {
                                    self.best_bid_shares = lvl.shares;
                                }
                            }
                        }
                        Side::Sell => {
                            // SAFETY: p_idx < PRICE_SLOTS.
                            let lvl = unsafe { self.ask_levels.get_unchecked_mut(p_idx) };
                            lvl.shares = lvl.shares.saturating_sub(event.shares as u64);
                            lvl.order_count = lvl.order_count.saturating_sub(1);
                            if lvl.order_count == 0 {
                                lvl.active = false;
                                Self::bitmap_clear(&mut self.ask_bitmap, price);
                            }
                            if price == self.best_ask_price {
                                if lvl.order_count == 0 {
                                    self.best_ask_price =
                                        Self::find_next_best_ask(&self.ask_bitmap, price);
                                    if self.best_ask_price < u32::MAX {
                                        let ni = Self::slot_idx(self.best_ask_price);
                                        // SAFETY: ni < PRICE_SLOTS.
                                        self.best_ask_shares = unsafe { self.ask_levels.get_unchecked(ni).shares };
                                    } else {
                                        self.best_ask_shares = 0;
                                    }
                                } else {
                                    self.best_ask_shares = lvl.shares;
                                }
                            }
                        }
                    }
                }
            }
            EventKind::OrderCancel | EventKind::OrderDelete => {
                let slot_idx = (event.order_id as usize) & self.order_map_mask;
                // SAFETY: slot_idx < MAX_ORDERS_INDEXED.
                let slot = unsafe { self.order_map.get_unchecked_mut(slot_idx) };
                if slot.active {
                    let price = slot.price;
                    let side = slot.side;
                    let shares = if event.kind == EventKind::OrderCancel {
                        event.shares
                    } else {
                        slot.shares
                    };
                    slot.active = false;
                    let p_idx = Self::slot_idx(price);
                    match side {
                        Side::Buy => {
                            // SAFETY: p_idx < PRICE_SLOTS.
                            let lvl = unsafe { self.bid_levels.get_unchecked_mut(p_idx) };
                            lvl.shares = lvl.shares.saturating_sub(shares as u64);
                            lvl.order_count = lvl.order_count.saturating_sub(1);
                            if lvl.order_count == 0 {
                                lvl.active = false;
                                Self::bitmap_clear(&mut self.bid_bitmap, price);
                            }
                            if price == self.best_bid_price {
                                if lvl.order_count == 0 {
                                    self.best_bid_price =
                                        Self::find_next_best_bid(&self.bid_bitmap, price);
                                    if self.best_bid_price > 0 {
                                        let ni = Self::slot_idx(self.best_bid_price);
                                        // SAFETY: ni < PRICE_SLOTS.
                                        self.best_bid_shares = unsafe { self.bid_levels.get_unchecked(ni).shares };
                                    } else {
                                        self.best_bid_shares = 0;
                                    }
                                } else {
                                    self.best_bid_shares = lvl.shares;
                                }
                            }
                        }
                        Side::Sell => {
                            // SAFETY: p_idx < PRICE_SLOTS.
                            let lvl = unsafe { self.ask_levels.get_unchecked_mut(p_idx) };
                            lvl.shares = lvl.shares.saturating_sub(shares as u64);
                            lvl.order_count = lvl.order_count.saturating_sub(1);
                            if lvl.order_count == 0 {
                                lvl.active = false;
                                Self::bitmap_clear(&mut self.ask_bitmap, price);
                            }
                            if price == self.best_ask_price {
                                if lvl.order_count == 0 {
                                    self.best_ask_price =
                                        Self::find_next_best_ask(&self.ask_bitmap, price);
                                    if self.best_ask_price < u32::MAX {
                                        let ni = Self::slot_idx(self.best_ask_price);
                                        // SAFETY: ni < PRICE_SLOTS.
                                        self.best_ask_shares = unsafe { self.ask_levels.get_unchecked(ni).shares };
                                    } else {
                                        self.best_ask_shares = 0;
                                    }
                                } else {
                                    self.best_ask_shares = lvl.shares;
                                }
                            }
                        }
                    }
                }
            }
            EventKind::OrderReplace => {
                let orig_slot_idx = (event.order_id as usize) & self.order_map_mask;
                // SAFETY: orig_slot_idx < MAX_ORDERS_INDEXED.
                let orig_slot = unsafe { self.order_map.get_unchecked_mut(orig_slot_idx) };
                if orig_slot.active {
                    let old_price = orig_slot.price;
                    let old_shares = orig_slot.shares;
                    let side = orig_slot.side;
                    orig_slot.active = false;
                    let old_p_idx = Self::slot_idx(old_price);
                    match side {
                        Side::Buy => {
                            // SAFETY: old_p_idx < PRICE_SLOTS.
                            let lvl = unsafe { self.bid_levels.get_unchecked_mut(old_p_idx) };
                            lvl.shares = lvl.shares.saturating_sub(old_shares as u64);
                            lvl.order_count = lvl.order_count.saturating_sub(1);
                            if lvl.order_count == 0 {
                                lvl.active = false;
                                Self::bitmap_clear(&mut self.bid_bitmap, old_price);
                            }
                            if old_price == self.best_bid_price {
                                if lvl.order_count == 0 {
                                    self.best_bid_price =
                                        Self::find_next_best_bid(&self.bid_bitmap, old_price);
                                    if self.best_bid_price > 0 {
                                        let ni = Self::slot_idx(self.best_bid_price);
                                        // SAFETY: ni < PRICE_SLOTS.
                                        self.best_bid_shares = unsafe { self.bid_levels.get_unchecked(ni).shares };
                                    } else {
                                        self.best_bid_shares = 0;
                                    }
                                } else {
                                    self.best_bid_shares = lvl.shares;
                                }
                            }
                        }
                        Side::Sell => {
                            // SAFETY: old_p_idx < PRICE_SLOTS.
                            let lvl = unsafe { self.ask_levels.get_unchecked_mut(old_p_idx) };
                            lvl.shares = lvl.shares.saturating_sub(old_shares as u64);
                            lvl.order_count = lvl.order_count.saturating_sub(1);
                            if lvl.order_count == 0 {
                                lvl.active = false;
                                Self::bitmap_clear(&mut self.ask_bitmap, old_price);
                            }
                            if old_price == self.best_ask_price {
                                if lvl.order_count == 0 {
                                    self.best_ask_price =
                                        Self::find_next_best_ask(&self.ask_bitmap, old_price);
                                    if self.best_ask_price < u32::MAX {
                                        let ni = Self::slot_idx(self.best_ask_price);
                                        // SAFETY: ni < PRICE_SLOTS.
                                        self.best_ask_shares = unsafe { self.ask_levels.get_unchecked(ni).shares };
                                    } else {
                                        self.best_ask_shares = 0;
                                    }
                                } else {
                                    self.best_ask_shares = lvl.shares;
                                }
                            }
                        }
                    }
                    let new_slot_idx = (event.new_order_id as usize) & self.order_map_mask;
                    // SAFETY: new_slot_idx < MAX_ORDERS_INDEXED.
                    let new_slot = unsafe { self.order_map.get_unchecked_mut(new_slot_idx) };
                    new_slot.price = event.price;
                    new_slot.shares = event.shares;
                    new_slot.side = side;
                    new_slot.active = true;
                    let new_p_idx = Self::slot_idx(event.price);
                    match side {
                        Side::Buy => {
                            // SAFETY: new_p_idx < PRICE_SLOTS.
                            let lvl = unsafe { self.bid_levels.get_unchecked_mut(new_p_idx) };
                            lvl.shares = lvl.shares.saturating_add(event.shares as u64);
                            lvl.order_count += 1;
                            lvl.active = true;
                            Self::bitmap_set(&mut self.bid_bitmap, event.price);
                            if event.price >= self.best_bid_price {
                                self.best_bid_price = event.price;
                                self.best_bid_shares = lvl.shares;
                            }
                        }
                        Side::Sell => {
                            // SAFETY: new_p_idx < PRICE_SLOTS.
                            let lvl = unsafe { self.ask_levels.get_unchecked_mut(new_p_idx) };
                            lvl.shares = lvl.shares.saturating_add(event.shares as u64);
                            lvl.order_count += 1;
                            lvl.active = true;
                            Self::bitmap_set(&mut self.ask_bitmap, event.price);
                            if event.price <= self.best_ask_price {
                                self.best_ask_price = event.price;
                                self.best_ask_shares = lvl.shares;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        let bbo = self.bbo();
        probes::stage_end(StageId::LobUpdate, t_begin);
        Some(bbo)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lob_bbo_tracking() {
        let mut lob = LimitOrderBook::new(*b"AAPL    ");
        let mut add_bid = MarketEvent::default();
        add_bid.kind = EventKind::AddOrder;
        add_bid.order_id = 1;
        add_bid.price = 18000;
        add_bid.shares = 100;
        add_bid.side = Side::Buy;
        lob.apply_event(&add_bid);
        let mut add_ask = MarketEvent::default();
        add_ask.kind = EventKind::AddOrder;
        add_ask.order_id = 2;
        add_ask.price = 18010;
        add_ask.shares = 200;
        add_ask.side = Side::Sell;
        lob.apply_event(&add_ask);
        let bbo = lob.bbo();
        assert_eq!(bbo.bid_price, 18000);
        assert_eq!(bbo.bid_shares, 100);
        assert_eq!(bbo.ask_price, 18010);
        assert_eq!(bbo.ask_shares, 200);
        assert_eq!(bbo.spread, 10);
    }
    #[test]
    fn lob_bid_depletion_scans_down() {
        let mut lob = LimitOrderBook::new(*b"AAPL    ");
        let mut e1 = MarketEvent::default();
        e1.kind = EventKind::AddOrder;
        e1.order_id = 1;
        e1.price = 18000;
        e1.shares = 100;
        e1.side = Side::Buy;
        lob.apply_event(&e1);
        let mut e2 = MarketEvent::default();
        e2.kind = EventKind::AddOrder;
        e2.order_id = 2;
        e2.price = 17990;
        e2.shares = 200;
        e2.side = Side::Buy;
        lob.apply_event(&e2);
        assert_eq!(lob.best_bid_price, 18000);
        let mut del = MarketEvent::default();
        del.kind = EventKind::OrderDelete;
        del.order_id = 1;
        lob.apply_event(&del);
        assert_eq!(lob.best_bid_price, 17990);
        assert_eq!(lob.best_bid_shares, 200);
    }
    #[test]
    fn lob_ask_depletion_scans_up() {
        let mut lob = LimitOrderBook::new(*b"AAPL    ");
        let mut e1 = MarketEvent::default();
        e1.kind = EventKind::AddOrder;
        e1.order_id = 10;
        e1.price = 18010;
        e1.shares = 100;
        e1.side = Side::Sell;
        lob.apply_event(&e1);
        let mut e2 = MarketEvent::default();
        e2.kind = EventKind::AddOrder;
        e2.order_id = 11;
        e2.price = 18020;
        e2.shares = 300;
        e2.side = Side::Sell;
        lob.apply_event(&e2);
        assert_eq!(lob.best_ask_price, 18010);
        let mut del = MarketEvent::default();
        del.kind = EventKind::OrderDelete;
        del.order_id = 10;
        lob.apply_event(&del);
        assert_eq!(lob.best_ask_price, 18020);
        assert_eq!(lob.best_ask_shares, 300);
    }
    #[test]
    fn lob_full_depletion_zeroes_bbo() {
        let mut lob = LimitOrderBook::new(*b"AAPL    ");
        let mut e1 = MarketEvent::default();
        e1.kind = EventKind::AddOrder;
        e1.order_id = 1;
        e1.price = 18000;
        e1.shares = 100;
        e1.side = Side::Buy;
        lob.apply_event(&e1);
        let mut del = MarketEvent::default();
        del.kind = EventKind::OrderDelete;
        del.order_id = 1;
        lob.apply_event(&del);
        assert_eq!(lob.best_bid_price, 0);
        assert_eq!(lob.best_bid_shares, 0);
    }
}
impl LimitOrderBook {
    #[inline(always)]
    pub fn shares_at_price(&self, price: u32, side: Side) -> u64 {
        let p_idx = Self::slot_idx(price);
        match side {
            // SAFETY: p_idx < PRICE_SLOTS.
            Side::Buy => unsafe { self.bid_levels.get_unchecked(p_idx).shares },
            // SAFETY: p_idx < PRICE_SLOTS.
            Side::Sell => unsafe { self.ask_levels.get_unchecked(p_idx).shares },
        }
    }
    #[inline(always)]
    pub fn order_info(&self, order_id: u64) -> Option<(u32, u32, Side)> {
        let slot_idx = (order_id as usize) & self.order_map_mask;
        // SAFETY: slot_idx < MAX_ORDERS_INDEXED.
        let slot = unsafe { self.order_map.get_unchecked(slot_idx) };
        if slot.active {
            Some((slot.price, slot.shares, slot.side))
        } else {
            None
        }
    }
}
impl LimitOrderBook {
    pub fn clear(&mut self, new_symbol: [u8; 8]) {
        self.symbol = new_symbol;
        self.best_bid_price = 0;
        self.best_bid_shares = 0;
        self.best_ask_price = u32::MAX;
        self.best_ask_shares = 0;
        self.bid_bitmap.fill(0);
        self.ask_bitmap.fill(0);
    }
}
#[cfg(test)]
mod tests_v5 {
    use super::*;
    fn add(order_id: u64, price: u32, shares: u32, side: Side) -> MarketEvent {
        let mut e = MarketEvent::default();
        e.kind = EventKind::AddOrder;
        e.order_id = order_id;
        e.price = price;
        e.shares = shares;
        e.side = side;
        e
    }
    fn del(order_id: u64) -> MarketEvent {
        let mut e = MarketEvent::default();
        e.kind = EventKind::OrderDelete;
        e.order_id = order_id;
        e
    }
    fn cancel(order_id: u64, shares: u32) -> MarketEvent {
        let mut e = MarketEvent::default();
        e.kind = EventKind::OrderCancel;
        e.order_id = order_id;
        e.shares = shares;
        e
    }
    fn replace(order_id: u64, new_order_id: u64, price: u32, shares: u32) -> MarketEvent {
        let mut e = MarketEvent::default();
        e.kind = EventKind::OrderReplace;
        e.order_id = order_id;
        e.new_order_id = new_order_id;
        e.price = price;
        e.shares = shares;
        e
    }
    #[test]
    fn clear_then_reuse_produces_clean_bbo() {
        let mut lob = LimitOrderBook::new(*b"OLD     ");
        lob.apply_event(&add(1, 100, 500, Side::Buy));
        lob.apply_event(&add(2, 200, 300, Side::Sell));
        assert_eq!(lob.best_bid_price, 100);
        lob.clear(*b"NEW     ");
        assert_eq!(lob.best_bid_price, 0);
        assert_eq!(lob.best_ask_price, u32::MAX);
        assert_eq!(lob.symbol, *b"NEW     ");
        lob.apply_event(&add(3, 150, 100, Side::Buy));
        let bbo = lob.bbo();
        assert_eq!(bbo.bid_price, 150);
        assert_eq!(bbo.bid_shares, 100);
        assert_eq!(bbo.ask_price, 0);
    }
    #[test]
    fn replace_removes_old_adds_new_updates_bbo() {
        let mut lob = LimitOrderBook::new(*b"REPL    ");
        lob.apply_event(&add(10, 100, 200, Side::Buy));
        lob.apply_event(&add(20, 110, 300, Side::Buy));
        assert_eq!(lob.best_bid_price, 110);
        lob.apply_event(&replace(20, 21, 90, 500));
        assert_eq!(lob.best_bid_price, 100);
        assert_eq!(lob.shares_at_price(90, Side::Buy), 500);
        assert_eq!(lob.shares_at_price(110, Side::Buy), 0);
        assert!(lob.order_info(20).is_none());
        let info = lob.order_info(21).unwrap();
        assert_eq!(info.0, 90);
        assert_eq!(info.1, 500);
    }
    #[test]
    fn cancel_decrements_level_and_deactivates_slot() {
        let mut lob = LimitOrderBook::new(*b"PART    ");
        lob.apply_event(&add(5, 100, 1000, Side::Sell));
        lob.apply_event(&add(6, 100, 500, Side::Sell));
        assert_eq!(lob.shares_at_price(100, Side::Sell), 1500);
        lob.apply_event(&cancel(5, 400));
        assert_eq!(lob.shares_at_price(100, Side::Sell), 1100);
        assert!(lob.order_info(5).is_none());
        assert!(lob.order_info(6).is_some());
    }
    #[test]
    fn noop_events_do_not_mutate() {
        let mut lob = LimitOrderBook::new(*b"NOOP    ");
        lob.apply_event(&add(1, 100, 100, Side::Buy));
        let mut trade = MarketEvent::default();
        trade.kind = EventKind::Trade;
        trade.order_id = 1;
        trade.shares = 50;
        lob.apply_event(&trade);
        assert_eq!(lob.best_bid_price, 100);
        assert_eq!(lob.best_bid_shares, 100);
        assert!(lob.order_info(1).is_some());
    }
    #[test]
    fn delete_inactive_order_is_noop() {
        let mut lob = LimitOrderBook::new(*b"INACT   ");
        lob.apply_event(&add(1, 100, 100, Side::Buy));
        lob.apply_event(&del(1));
        lob.apply_event(&del(1));
        assert_eq!(lob.best_bid_price, 0);
    }
    #[test]
    fn clear_preserves_stale_order_map_safely() {
        let mut lob = LimitOrderBook::new(*b"STALE   ");
        lob.apply_event(&add(42, 100, 500, Side::Buy));
        lob.clear(*b"FRESH   ");
        assert!(lob.order_info(42).is_some());
        lob.apply_event(&add(42, 200, 100, Side::Sell));
        let info = lob.order_info(42).unwrap();
        assert_eq!(info.0, 200);
        assert_eq!(info.1, 100);
        assert_eq!(info.2, Side::Sell);
    }
}
