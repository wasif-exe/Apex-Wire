use crate::types::{DemConfig, LocateState, SignalAction, SignalDecision};
use aw_exchange::microstructure::{compute_microprice, compute_ofi};
use aw_exchange::order::Side;

#[inline(always)]
pub fn evaluate_alpha(
    state: &mut LocateState,
    cfg: &DemConfig,
    locate: u16,
) -> SignalDecision {
    if state.best_bid_p == 0 || state.best_ask_p == u32::MAX || state.best_bid_p >= state.best_ask_p {
        return SignalDecision::default();
    }
    let ofi_step = compute_ofi(
        state.prev_bid_p,
        state.prev_bid_q,
        state.prev_ask_p,
        state.prev_ask_q,
        state.best_bid_p,
        state.best_bid_q,
        state.best_ask_p,
        state.best_ask_q,
    );
    state.ofi_delta = ofi_step;
    state.cumulative_ofi = state.cumulative_ofi.saturating_add(ofi_step);
    let mp = compute_microprice(
        state.best_bid_p,
        state.best_bid_q,
        state.best_ask_p,
        state.best_ask_q,
    );
    let prev_mp = if state.last_microprice == 0.0 { mp } else { state.last_microprice };
    state.prev_microprice = prev_mp;
    state.last_microprice = mp;
    let mp_delta = mp - prev_mp;

    let mut decision = SignalDecision::default();
    decision.locate = locate;
    decision.ofi = ofi_step;
    decision.microprice = mp;

    if state.active_bid_token != 0 && (state.active_bid_price != state.best_bid_p || ofi_step < 0) {
        decision.action = SignalAction::CancelBid;
        decision.side = Side::Buy;
        decision.order_token = state.active_bid_token;
        decision.price = state.active_bid_price;
        decision.shares = state.active_bid_shares;
        state.active_bid_token = 0;
        state.active_bid_price = 0;
        state.active_bid_shares = 0;
        return decision;
    }
    if state.active_ask_token != 0 && (state.active_ask_price != state.best_ask_p || ofi_step > 0) {
        decision.action = SignalAction::CancelAsk;
        decision.side = Side::Sell;
        decision.order_token = state.active_ask_token;
        decision.price = state.active_ask_price;
        decision.shares = state.active_ask_shares;
        state.active_ask_token = 0;
        state.active_ask_price = 0;
        state.active_ask_shares = 0;
        return decision;
    }

    let inv_adj = (state.position as f64 * cfg.inventory_dampening_factor) as i64;
    let buy_ofi_trigger = cfg.ofi_threshold.saturating_add(inv_adj);
    let sell_ofi_trigger = (-cfg.ofi_threshold).saturating_add(inv_adj);

    let is_buy = ofi_step >= buy_ofi_trigger
        && mp_delta >= cfg.microprice_delta_threshold
        && state.position < cfg.max_position
        && state.active_bid_token == 0;
    let is_sell = ofi_step <= sell_ofi_trigger
        && mp_delta <= -cfg.microprice_delta_threshold
        && state.position > -cfg.max_position
        && state.active_ask_token == 0;

    if is_buy {
        let mid_p = ((state.best_bid_p as u64) + (state.best_ask_p as u64)) >> 1;
        let collar_delta = (mid_p * (cfg.max_collar_bps as u64)) / 10000;
        let min_allowed_price = mid_p.saturating_sub(collar_delta).max(1) as u32;
        let max_allowed_price = mid_p.saturating_add(collar_delta).min(u32::MAX as u64) as u32;
        let order_price = state.best_bid_p;
        if order_price >= min_allowed_price && order_price <= max_allowed_price {
            let max_buyable = (cfg.max_position - state.position) as u32;
            let shares = cfg.default_order_shares.min(max_buyable).min(cfg.max_order_shares);
            if shares > 0 {
                state.order_seq = state.order_seq.wrapping_add(1);
                let token = ((locate as u64) << 32) | (state.order_seq as u64);
                state.active_bid_token = token;
                state.active_bid_price = order_price;
                state.active_bid_shares = shares;
                decision.action = SignalAction::EnterBuy;
                decision.side = Side::Buy;
                decision.order_token = token;
                decision.price = order_price;
                decision.shares = shares;
                decision.confidence = (ofi_step.abs().min(u32::MAX as i64)) as u32;
                return decision;
            }
        }
    }
    if is_sell {
        let mid_p = ((state.best_bid_p as u64) + (state.best_ask_p as u64)) >> 1;
        let collar_delta = (mid_p * (cfg.max_collar_bps as u64)) / 10000;
        let min_allowed_price = mid_p.saturating_sub(collar_delta).max(1) as u32;
        let max_allowed_price = mid_p.saturating_add(collar_delta).min(u32::MAX as u64) as u32;
        let order_price = state.best_ask_p;
        if order_price >= min_allowed_price && order_price <= max_allowed_price {
            let max_sellable = (cfg.max_position + state.position) as u32;
            let shares = cfg.default_order_shares.min(max_sellable).min(cfg.max_order_shares);
            if shares > 0 {
                state.order_seq = state.order_seq.wrapping_add(1);
                let token = ((locate as u64) << 32) | (state.order_seq as u64);
                state.active_ask_token = token;
                state.active_ask_price = order_price;
                state.active_ask_shares = shares;
                decision.action = SignalAction::EnterSell;
                decision.side = Side::Sell;
                decision.order_token = token;
                decision.price = order_price;
                decision.shares = shares;
                decision.confidence = (ofi_step.abs().min(u32::MAX as i64)) as u32;
                return decision;
            }
        }
    }
    decision
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_alpha_evaluation_buy() {
        let mut state = LocateState::default();
        let cfg = DemConfig {
            ofi_threshold: 100,
            microprice_delta_threshold: 0.5,
            inventory_dampening_factor: 1.0,
            max_position: 1000,
            default_order_shares: 100,
            max_order_shares: 500,
            max_collar_bps: 500,
            ..Default::default()
        };
        state.prev_bid_p = 10000;
        state.prev_bid_q = 100;
        state.prev_ask_p = 10020;
        state.prev_ask_q = 100;
        state.last_microprice = 10010.0;
        state.best_bid_p = 10010;
        state.best_bid_q = 500;
        state.best_ask_p = 10020;
        state.best_ask_q = 100;
        let d = evaluate_alpha(&mut state, &cfg, 1);
        assert_eq!(d.action, SignalAction::EnterBuy);
        assert_eq!(d.price, 10010);
        assert_eq!(d.shares, 100);
        assert_eq!(d.side, Side::Buy);
    }

    #[test]
    fn test_alpha_evaluation_sell() {
        let mut state = LocateState::default();
        let cfg = DemConfig {
            ofi_threshold: 100,
            microprice_delta_threshold: 0.5,
            inventory_dampening_factor: 1.0,
            max_position: 1000,
            default_order_shares: 100,
            max_order_shares: 500,
            max_collar_bps: 500,
            ..Default::default()
        };
        state.prev_bid_p = 10000;
        state.prev_bid_q = 100;
        state.prev_ask_p = 10020;
        state.prev_ask_q = 100;
        state.last_microprice = 10010.0;
        state.best_bid_p = 10000;
        state.best_bid_q = 100;
        state.best_ask_p = 10010;
        state.best_ask_q = 500;
        let d = evaluate_alpha(&mut state, &cfg, 1);
        assert_eq!(d.action, SignalAction::EnterSell);
        assert_eq!(d.price, 10010);
        assert_eq!(d.shares, 100);
        assert_eq!(d.side, Side::Sell);
    }
}
