#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Side {
    #[default]
    Buy = b'B',
    Sell = b'S',
}

impl Side {
    #[inline(always)]
    pub fn is_buy(self) -> bool {
        self == Side::Buy
    }

    #[inline(always)]
    pub fn is_sell(self) -> bool {
        self == Side::Sell
    }
}

impl From<u8> for Side {
    #[inline(always)]
    fn from(b: u8) -> Self {
        if b == b'B' || b == b'b' {
            Side::Buy
        } else {
            Side::Sell
        }
    }
}

impl From<Side> for u8 {
    #[inline(always)]
    fn from(s: Side) -> Self {
        s as u8
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum EventKind {
    #[default]
    None = 0,
    AddOrder = 1,
    AddOrderMpid = 2,
    OrderExecuted = 3,
    OrderExecutedWithPrice = 4,
    OrderCancel = 5,
    OrderDelete = 6,
    OrderReplace = 7,
    Trade = 8,
    CrossTrade = 9,
    BrokenTrade = 10,
    TradingAction = 11,
    StockTradingAction = 12,
    SystemEvent = 13,
    StockDirectory = 14,
    RegShoRestriction = 15,
    MarketParticipantPosition = 16,
    MwcbDeclineLevel = 17,
    MwcbStatus = 18,
    IpoQuotingPeriod = 19,
    Rpii = 20,
    LuldAuctionCollar = 21,
    Noop = 22,
}

#[allow(non_upper_case_globals)]
impl EventKind {
    pub const Add: EventKind = EventKind::AddOrder;
    pub const Execute: EventKind = EventKind::OrderExecuted;
    pub const ExecutePrice: EventKind = EventKind::OrderExecutedWithPrice;
    pub const Cancel: EventKind = EventKind::OrderCancel;
    pub const Delete: EventKind = EventKind::OrderDelete;
    pub const Replace: EventKind = EventKind::OrderReplace;
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C, align(64))]
pub struct MarketEvent {
    pub timestamp_ns: u64,
    pub order_id: u64,
    pub new_order_id: u64,
    pub match_number: u64,
    pub price: u32,
    pub shares: u32,
    pub symbol: [u8; 8],
    pub stock_locate: u16,
    pub tracking_number: u16,
    pub side: Side,
    pub kind: EventKind,
    pub printable: u8,
    pub cross_type: u8,
    pub _padding: [u8; 16],
}

impl Default for MarketEvent {
    fn default() -> Self {
        Self {
            timestamp_ns: 0,
            order_id: 0,
            new_order_id: 0,
            match_number: 0,
            price: 0,
            shares: 0,
            symbol: [b' '; 8],
            stock_locate: 0,
            tracking_number: 0,
            side: Side::default(),
            kind: EventKind::default(),
            printable: b'Y',
            cross_type: 0,
            _padding: [0u8; 16],
        }
    }
}
