#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MicrostructureSignals {
    pub microprice: f64,
    pub ofi: i64,
    pub spread: u32,
    pub mid_price: f64,
    pub weighted_mid: f64,
}
#[inline(always)]
pub fn compute_microprice(bid_price: u32, bid_qty: u64, ask_price: u32, ask_qty: u64) -> f64 {
    let total_qty = bid_qty + ask_qty;
    if total_qty == 0 {
        return (bid_price as f64 + ask_price as f64) * 0.5;
    }
    let spread = ask_price.wrapping_sub(bid_price);
    let weighted_spread = ((spread as u64) * bid_qty) as f64;
    (bid_price as f64) + (weighted_spread / (total_qty as f64))
}
#[allow(clippy::too_many_arguments)]
#[inline(always)]
pub fn compute_ofi(
    prev_bid_p: u32,
    prev_bid_q: u64,
    prev_ask_p: u32,
    prev_ask_q: u64,
    curr_bid_p: u32,
    curr_bid_q: u64,
    curr_ask_p: u32,
    curr_ask_q: u64,
) -> i64 {
    let bid_delta: i64 = match curr_bid_p.cmp(&prev_bid_p) {
        core::cmp::Ordering::Greater => curr_bid_q as i64,
        core::cmp::Ordering::Equal => (curr_bid_q as i64) - (prev_bid_q as i64),
        core::cmp::Ordering::Less => -(prev_bid_q as i64),
    };
    let ask_delta: i64 = match curr_ask_p.cmp(&prev_ask_p) {
        core::cmp::Ordering::Less => curr_ask_q as i64,
        core::cmp::Ordering::Equal => (curr_ask_q as i64) - (prev_ask_q as i64),
        core::cmp::Ordering::Greater => -(prev_ask_q as i64),
    };
    bid_delta - ask_delta
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_microprice_balanced() {
        let mp = compute_microprice(10000, 100, 10010, 100);
        assert!((mp - 10005.0).abs() < 1e-6);
    }
    #[test]
    fn test_microprice_imbalance() {
        let mp = compute_microprice(10000, 900, 10010, 100);
        assert!((mp - 10009.0).abs() < 1e-6);
    }
    #[test]
    fn test_ofi_bid_increase() {
        let ofi = compute_ofi(10000, 100, 10010, 100, 10000, 200, 10010, 100);
        assert_eq!(ofi, 100);
    }
    #[test]
    fn test_ofi_price_shift() {
        let ofi = compute_ofi(10000, 100, 10010, 100, 10005, 50, 10010, 100);
        assert_eq!(ofi, 50);
    }
    #[test]
    fn test_ofi_ask_lift() {
        let ofi = compute_ofi(10000, 100, 10010, 100, 10000, 100, 10010, 50);
        assert_eq!(ofi, 50);
    }
}
