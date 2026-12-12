#[cfg(target_arch = "x86_64")]
use std::arch::x86_64::*;
use aw_exchange::ouch::{
    CAPACITY_PRINCIPAL, CROSS_NONE, CUSTOMER_RETAIL, DISPLAY_YES, MSG_CANCEL_ORDER,
    MSG_ENTER_ORDER, SWEEP_NO,
};

#[repr(C, align(64))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OuchFrameBuffer {
    pub data: [u8; 64],
    pub len: usize,
}

impl Default for OuchFrameBuffer {
    #[inline(always)]
    fn default() -> Self {
        Self {
            data: [0u8; 64],
            len: 0,
        }
    }
}

#[inline(always)]
pub fn format_order_token(token: u64, out: &mut [u8; 14]) {
    out[0] = b'D';
    out[1] = b'E';
    out[2] = b'M';
    out[3] = b'0' + ((token / 10_000_000_000) % 10) as u8;
    out[4] = b'0' + ((token / 1_000_000_000) % 10) as u8;
    out[5] = b'0' + ((token / 100_000_000) % 10) as u8;
    out[6] = b'0' + ((token / 10_000_000) % 10) as u8;
    out[7] = b'0' + ((token / 1_000_000) % 10) as u8;
    out[8] = b'0' + ((token / 100_000) % 10) as u8;
    out[9] = b'0' + ((token / 10_000) % 10) as u8;
    out[10] = b'0' + ((token / 1_000) % 10) as u8;
    out[11] = b'0' + ((token / 100) % 10) as u8;
    out[12] = b'0' + ((token / 10) % 10) as u8;
    out[13] = b'0' + (token % 10) as u8;
}

#[inline(always)]
pub fn format_enter_order_scalar(
    order_token: &[u8; 14],
    side: u8,
    shares: u32,
    stock: &[u8; 8],
    price: u32,
    tif: u32,
    firm: &[u8; 4],
    out: &mut [u8; 64],
) -> usize {
    let msg_len = 48u16;
    out[0..2].copy_from_slice(&msg_len.to_be_bytes());
    out[2] = MSG_ENTER_ORDER;
    out[3..17].copy_from_slice(order_token);
    out[17] = side;
    out[18..22].copy_from_slice(&shares.to_be_bytes());
    out[22..30].copy_from_slice(stock);
    out[30..34].copy_from_slice(&price.to_be_bytes());
    out[34..38].copy_from_slice(&tif.to_be_bytes());
    out[38..42].copy_from_slice(firm);
    out[42] = DISPLAY_YES;
    out[43] = CAPACITY_PRINCIPAL;
    out[44] = SWEEP_NO;
    out[45..49].copy_from_slice(&0u32.to_be_bytes());
    out[49] = CROSS_NONE;
    out[50] = CUSTOMER_RETAIL;
    out[51..55].copy_from_slice(&[0u8; 4]);
    55
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f", enable = "avx512bw", enable = "avx512vl")]
pub unsafe fn format_enter_order_avx512(
    order_token: &[u8; 14],
    side: u8,
    shares: u32,
    stock: &[u8; 8],
    price: u32,
    tif: u32,
    firm: &[u8; 4],
    out: &mut [u8; 64],
) -> usize {
    let mut temp = [0u8; 64];
    let msg_len = 48u16;
    temp[0..2].copy_from_slice(&msg_len.to_be_bytes());
    temp[2] = MSG_ENTER_ORDER;
    temp[3..17].copy_from_slice(order_token);
    temp[17] = side;
    temp[18..22].copy_from_slice(&shares.to_be_bytes());
    temp[22..30].copy_from_slice(stock);
    temp[30..34].copy_from_slice(&price.to_be_bytes());
    temp[34..38].copy_from_slice(&tif.to_be_bytes());
    temp[38..42].copy_from_slice(firm);
    temp[42] = DISPLAY_YES;
    temp[43] = CAPACITY_PRINCIPAL;
    temp[44] = SWEEP_NO;
    temp[45..49].copy_from_slice(&0u32.to_be_bytes());
    temp[49] = CROSS_NONE;
    temp[50] = CUSTOMER_RETAIL;
    temp[51..55].copy_from_slice(&[0u8; 4]);
    let reg = _mm512_loadu_si512(temp.as_ptr() as *const __m512i);
    _mm512_storeu_si512(out.as_mut_ptr() as *mut __m512i, reg);
    55
}

#[inline(always)]
pub fn format_enter_order_simd(
    order_token: &[u8; 14],
    side: u8,
    shares: u32,
    stock: &[u8; 8],
    price: u32,
    tif: u32,
    firm: &[u8; 4],
    out: &mut [u8; 64],
) -> usize {
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: AVX512 features guaranteed by Sapphire Rapids native compilation.
        unsafe {
            return format_enter_order_avx512(order_token, side, shares, stock, price, tif, firm, out);
        }
    }
    #[allow(unreachable_code)]
    format_enter_order_scalar(order_token, side, shares, stock, price, tif, firm, out)
}

#[inline(always)]
pub fn format_cancel_order_scalar(
    order_token: &[u8; 14],
    shares: u32,
    out: &mut [u8; 64],
) -> usize {
    let msg_len = 18u16;
    out[0..2].copy_from_slice(&msg_len.to_be_bytes());
    out[2] = MSG_CANCEL_ORDER;
    out[3..17].copy_from_slice(order_token);
    out[17..21].copy_from_slice(&shares.to_be_bytes());
    21
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
pub unsafe fn format_cancel_order_avx2(
    order_token: &[u8; 14],
    shares: u32,
    out: &mut [u8; 64],
) -> usize {
    let mut temp = [0u8; 32];
    let msg_len = 18u16;
    temp[0..2].copy_from_slice(&msg_len.to_be_bytes());
    temp[2] = MSG_CANCEL_ORDER;
    temp[3..17].copy_from_slice(order_token);
    temp[17..21].copy_from_slice(&shares.to_be_bytes());
    let reg = _mm256_loadu_si256(temp.as_ptr() as *const __m256i);
    _mm256_storeu_si256(out.as_mut_ptr() as *mut __m256i, reg);
    21
}

#[inline(always)]
pub fn format_cancel_order_simd(
    order_token: &[u8; 14],
    shares: u32,
    out: &mut [u8; 64],
) -> usize {
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: AVX2 guaranteed by target-cpu=native compilation.
        unsafe {
            return format_cancel_order_avx2(order_token, shares, out);
        }
    }
    #[allow(unreachable_code)]
    format_cancel_order_scalar(order_token, shares, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aw_exchange::ouch::{SIDE_BUY};

    #[test]
    fn test_format_order_token() {
        let mut token_buf = [0u8; 14];
        format_order_token(42, &mut token_buf);
        assert_eq!(&token_buf, b"DEM00000000042");
    }

    #[test]
    fn test_format_enter_order_simd() {
        let mut out = [0u8; 64];
        let mut token = [0u8; 14];
        format_order_token(12345, &mut token);
        let stock = *b"AAPL    ";
        let firm = *b"DEM1";
        let len = format_enter_order_simd(&token, SIDE_BUY, 100, &stock, 1855000, 0, &firm, &mut out);
        assert_eq!(len, 55);
        assert_eq!(u16::from_be_bytes([out[0], out[1]]), 48);
        assert_eq!(out[2], MSG_ENTER_ORDER);
        assert_eq!(&out[3..17], b"DEM00000012345");
        assert_eq!(out[17], SIDE_BUY);
        assert_eq!(u32::from_be_bytes([out[18], out[19], out[20], out[21]]), 100);
        assert_eq!(&out[22..30], b"AAPL    ");
        assert_eq!(u32::from_be_bytes([out[30], out[31], out[32], out[33]]), 1855000);
    }

    #[test]
    fn test_format_cancel_order_simd() {
        let mut out = [0u8; 64];
        let mut token = [0u8; 14];
        format_order_token(12345, &mut token);
        let len = format_cancel_order_simd(&token, 100, &mut out);
        assert_eq!(len, 21);
        assert_eq!(u16::from_be_bytes([out[0], out[1]]), 18);
        assert_eq!(out[2], MSG_CANCEL_ORDER);
        assert_eq!(&out[3..17], b"DEM00000012345");
        assert_eq!(u32::from_be_bytes([out[17], out[18], out[19], out[20]]), 100);
    }
}
