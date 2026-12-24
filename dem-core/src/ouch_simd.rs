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

const DIGIT_TABLE: &[u8; 200] = b"\
00010203040506070809\
10111213141516171819\
20212223242526272829\
30313233343536373839\
40414243444546474849\
50515253545556575859\
60616263646566676869\
70717273747576777879\
80818283848586878889\
90919293949596979899";

const OUCH_ENTER_TAIL: [u8; 13] = [
    DISPLAY_YES,
    CAPACITY_PRINCIPAL,
    SWEEP_NO,
    0, 0, 0, 0,
    CROSS_NONE,
    CUSTOMER_RETAIL,
    0, 0, 0, 0,
];

#[inline(always)]
pub fn format_order_token(token: u64, out: &mut [u8; 14]) {
    format_order_token_at(token, out);
}

#[inline(always)]
pub fn format_order_token_at(token: u64, out: &mut [u8]) {
    let mut val = token;
    let d5 = (val % 100) as usize * 2;
    val /= 100;
    let d4 = (val % 100) as usize * 2;
    val /= 100;
    let d3 = (val % 100) as usize * 2;
    val /= 100;
    let d2 = (val % 100) as usize * 2;
    val /= 100;
    let d1 = (val % 100) as usize * 2;
    val /= 100;
    let digit0 = b'0' + (val % 10) as u8;
    // SAFETY: out has at least 14 bytes and all d indices are < 200 within DIGIT_TABLE bounds.
    unsafe {
        let p = out.as_mut_ptr();
        let tbl = DIGIT_TABLE.as_ptr();
        (p as *mut u32).write_unaligned(u32::from_ne_bytes([b'D', b'E', b'M', digit0]));
        (p.add(4) as *mut u16).write_unaligned((tbl.add(d1) as *const u16).read_unaligned());
        (p.add(6) as *mut u16).write_unaligned((tbl.add(d2) as *const u16).read_unaligned());
        (p.add(8) as *mut u16).write_unaligned((tbl.add(d3) as *const u16).read_unaligned());
        (p.add(10) as *mut u16).write_unaligned((tbl.add(d4) as *const u16).read_unaligned());
        (p.add(12) as *mut u16).write_unaligned((tbl.add(d5) as *const u16).read_unaligned());
    }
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
    let ptr = out.as_mut_ptr();
    // SAFETY: out is 64 bytes, all writes 0..55 are strictly within bounds.
    unsafe {
        (ptr as *mut u16).write_unaligned(48u16.to_be());
        *ptr.add(2) = MSG_ENTER_ORDER;
        core::ptr::copy_nonoverlapping(order_token.as_ptr(), ptr.add(3), 14);
        *ptr.add(17) = side;
        (ptr.add(18) as *mut u32).write_unaligned(shares.to_be());
        core::ptr::copy_nonoverlapping(stock.as_ptr(), ptr.add(22), 8);
        (ptr.add(30) as *mut u32).write_unaligned(price.to_be());
        (ptr.add(34) as *mut u32).write_unaligned(tif.to_be());
        core::ptr::copy_nonoverlapping(firm.as_ptr(), ptr.add(38), 4);
        core::ptr::copy_nonoverlapping(OUCH_ENTER_TAIL.as_ptr(), ptr.add(42), 13);
    }
    55
}

#[repr(C, align(64))]
struct Align64Buf([u8; 64]);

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
    let mut aligned = Align64Buf([0u8; 64]);
    let ptr = aligned.0.as_mut_ptr();
    (ptr as *mut u16).write_unaligned(48u16.to_be());
    *ptr.add(2) = MSG_ENTER_ORDER;
    core::ptr::copy_nonoverlapping(order_token.as_ptr(), ptr.add(3), 14);
    *ptr.add(17) = side;
    (ptr.add(18) as *mut u32).write_unaligned(shares.to_be());
    core::ptr::copy_nonoverlapping(stock.as_ptr(), ptr.add(22), 8);
    (ptr.add(30) as *mut u32).write_unaligned(price.to_be());
    (ptr.add(34) as *mut u32).write_unaligned(tif.to_be());
    core::ptr::copy_nonoverlapping(firm.as_ptr(), ptr.add(38), 4);
    core::ptr::copy_nonoverlapping(OUCH_ENTER_TAIL.as_ptr(), ptr.add(42), 13);
    let reg = _mm512_load_si512(ptr as *const __m512i);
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
    format_enter_order_scalar(order_token, side, shares, stock, price, tif, firm, out)
}

#[inline(always)]
pub fn format_cancel_order_scalar(
    order_token: &[u8; 14],
    shares: u32,
    out: &mut [u8; 64],
) -> usize {
    let ptr = out.as_mut_ptr();
    // SAFETY: out is 64 bytes, all writes 0..21 are strictly within bounds.
    unsafe {
        (ptr as *mut u16).write_unaligned(18u16.to_be());
        *ptr.add(2) = MSG_CANCEL_ORDER;
        core::ptr::copy_nonoverlapping(order_token.as_ptr(), ptr.add(3), 14);
        (ptr.add(17) as *mut u32).write_unaligned(shares.to_be());
    }
    21
}

#[repr(C, align(32))]
struct Align32Buf([u8; 32]);

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
pub unsafe fn format_cancel_order_avx2(
    order_token: &[u8; 14],
    shares: u32,
    out: &mut [u8; 64],
) -> usize {
    let mut aligned = Align32Buf([0u8; 32]);
    let ptr = aligned.0.as_mut_ptr();
    (ptr as *mut u16).write_unaligned(18u16.to_be());
    *ptr.add(2) = MSG_CANCEL_ORDER;
    core::ptr::copy_nonoverlapping(order_token.as_ptr(), ptr.add(3), 14);
    (ptr.add(17) as *mut u32).write_unaligned(shares.to_be());
    let reg = _mm256_load_si256(ptr as *const __m256i);
    _mm256_storeu_si256(out.as_mut_ptr() as *mut __m256i, reg);
    21
}

#[inline(always)]
pub fn format_cancel_order_simd(
    order_token: &[u8; 14],
    shares: u32,
    out: &mut [u8; 64],
) -> usize {
    format_cancel_order_scalar(order_token, shares, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aw_exchange::ouch::SIDE_BUY;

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
        assert_eq!(out[42], DISPLAY_YES);
        assert_eq!(out[43], CAPACITY_PRINCIPAL);
        assert_eq!(out[44], SWEEP_NO);
        assert_eq!(out[49], CROSS_NONE);
        assert_eq!(out[50], CUSTOMER_RETAIL);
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
