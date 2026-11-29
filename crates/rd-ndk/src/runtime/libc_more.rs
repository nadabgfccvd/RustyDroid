//! Símbolos de libc/libm/pthread/semaphore/tempo/rede que as bibliotecas
//! nativas de apps reais importam e que o shim principal de `runtime.rs`
//! ainda não tinha (`mbtowc`, `strtol`, `strftime`, `sem_*`, ...).
//!
//! Regras deste módulo:
//! - cada função segue o comportamento do C/POSIX para o caso modelado;
//!   o que não é modelado (ex.: `sem_open`, `pipe`, `poll`, `fopen`) não
//!   aparece aqui e continua caindo em `NOT_IMPLEMENTED` (fail closed);
//! - locale é `C` (ASCII), como o padrão do processo de um app Android:
//!   bytes ≥ 0x80 em conversões multibyte dão `EILSEQ`;
//! - processo de thread única: lock sem contenção dá sucesso; `sem_wait`
//!   que bloquearia para sempre é erro fatal, não espera infinita;
//! - fuso horário é UTC (o fuso do device não é modelado);
//! - `getcwd` devolve `/`, cwd inicial de todo processo de app Android.
//!
//! A parte pura (parse, calendário, formatação) é testada sem worker.

use super::{ioerr, Abi, Return, Runtime};
use crate::{RdError, Result};
use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const EINVAL: u32 = 22;
const ERANGE: u32 = 34;
const EAGAIN: u32 = 11;
const EILSEQ: u32 = 84;
const EOVERFLOW: u32 = 75;
const EAFNOSUPPORT: u32 = 97;
const ETIMEDOUT: u32 = 110;
const SEM_VALUE_MAX: u32 = 0x3fff_ffff;
const MAX_USLEEP_US: u64 = 2_000_000;
const MAX_NATIVE_COPY: usize = 16 * 1024 * 1024;

/// Estado host do módulo (string de fuso UTC e semáforos por endereço).
#[derive(Debug, Default)]
pub(crate) struct LibcState {
    utc_zone: Option<u64>,
    self_handle: Option<u64>,
    sems: BTreeMap<u64, u32>,
    /// Endereço da string "C" devolvida por setlocale (0 = ainda não alocada).
    c_locale: u64,
}

/// Campos de `struct tm` (bionic/glibc), já no formato C.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tm {
    pub sec: i32,
    pub min: i32,
    pub hour: i32,
    pub mday: i32,
    /// 0 = janeiro.
    pub mon: i32,
    /// Anos desde 1900.
    pub year: i32,
    /// 0 = domingo.
    pub wday: i32,
    /// 0 = 1º de janeiro.
    pub yday: i32,
}

fn is_c_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
}

/// Resultado de `strtol` sobre bytes (sem terminador).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct LongParse {
    pub value: i64,
    /// Índice logo após o último caractere consumido (0 = nenhuma conversão).
    pub end: usize,
    pub overflow: bool,
}

/// Resultado de `strtoul` / `strtoull` sobre bytes (sem terminador).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct UlongParse {
    pub value: u64,
    pub end: usize,
    pub overflow: bool,
}

/// `strtol` no locale C. `base` 0 (detecta `0x`/`0`) ou 2..=36.
#[cfg(test)]
pub(crate) fn parse_long(s: &[u8], base: i32) -> LongParse {
    parse_signed(s, base, false)
}

pub(crate) fn parse_signed(s: &[u8], base: i32, bits32: bool) -> LongParse {
    let mut i = 0;
    while i < s.len() && is_c_space(s[i]) {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let mut base = base as u32;
    let has_hex_prefix =
        |i: usize| s.len() >= i + 2 && s[i] == b'0' && (s[i + 1] == b'x' || s[i + 1] == b'X');
    if (base == 0 || base == 16) && has_hex_prefix(i) {
        // "0x" só é prefixo se vier dígito hex depois; senão converte o "0".
        if s.get(i + 2)
            .is_some_and(|c| (*c as char).is_ascii_hexdigit())
        {
            base = 16;
            i += 2;
        }
    }
    if base == 0 {
        base = if s.get(i) == Some(&b'0') { 8 } else { 10 };
    }
    let digit_start = i;
    let mut acc: u128 = 0;
    let mut overflow = false;
    let limit: u128 = match (bits32, neg) {
        (true, true) => i32::MIN.unsigned_abs() as u128,
        (true, false) => i32::MAX as u128,
        (false, true) => i64::MIN.unsigned_abs() as u128,
        (false, false) => i64::MAX as u128,
    };
    while i < s.len() {
        let Some(d) = (s[i] as char).to_digit(36) else {
            break;
        };
        if d >= base {
            break;
        }
        if !overflow {
            acc = acc * base as u128 + d as u128;
            if acc > limit {
                overflow = true;
            }
        }
        i += 1;
    }
    if i == digit_start {
        return LongParse {
            value: 0,
            end: 0,
            overflow: false,
        };
    }
    let value = if overflow {
        match (bits32, neg) {
            (true, true) => i64::from(i32::MIN),
            (true, false) => i64::from(i32::MAX),
            (false, true) => i64::MIN,
            (false, false) => i64::MAX,
        }
    } else if neg {
        (-(acc as i128)) as i64
    } else {
        acc as i64
    };
    LongParse {
        value,
        end: i,
        overflow,
    }
}

/// `strtoul` / `strtoull` no locale C (C99 7.22.1.4).
pub(crate) fn parse_unsigned(s: &[u8], base: i32, bits32: bool) -> UlongParse {
    let mut i = 0;
    while i < s.len() && is_c_space(s[i]) {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let mut base = base as u32;
    let has_hex_prefix =
        |i: usize| s.len() >= i + 2 && s[i] == b'0' && (s[i + 1] == b'x' || s[i + 1] == b'X');
    if (base == 0 || base == 16)
        && has_hex_prefix(i)
        && s.get(i + 2).is_some_and(u8::is_ascii_hexdigit)
    {
        base = 16;
        i += 2;
    }
    if base == 0 {
        base = if s.get(i) == Some(&b'0') { 8 } else { 10 };
    }
    let digit_start = i;
    let mut acc: u128 = 0;
    let mut overflow = false;
    let limit: u128 = if bits32 {
        u32::MAX as u128
    } else {
        u64::MAX as u128
    };
    while i < s.len() {
        let Some(d) = (s[i] as char).to_digit(36) else {
            break;
        };
        if d >= base {
            break;
        }
        if !overflow {
            acc = acc * base as u128 + d as u128;
            if acc > limit {
                overflow = true;
            }
        }
        i += 1;
    }
    if i == digit_start {
        return UlongParse {
            value: 0,
            end: 0,
            overflow: false,
        };
    }
    let value = if overflow {
        limit as u64
    } else if neg {
        if bits32 {
            u64::from((acc as u32).wrapping_neg())
        } else {
            (acc as u64).wrapping_neg()
        }
    } else {
        acc as u64
    };
    UlongParse {
        value,
        end: i,
        overflow,
    }
}

/// Prefixo decimal de `strtod` no locale C: `[ws][+-]dígitos[.dígitos][e[+-]dígitos]`.
/// Devolve `(valor, bytes consumidos)`; sem conversão → `(0.0, 0)`.
pub(crate) fn parse_double_prefix(s: &[u8]) -> (f64, usize) {
    let mut i = 0;
    while i < s.len() && is_c_space(s[i]) {
        i += 1;
    }
    let start = i;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        i += 1;
    }
    let mut digits = 0;
    while i < s.len() && s[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < s.len() && s[i] == b'.' {
        i += 1;
        while i < s.len() && s[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return (0.0, 0);
    }
    if i < s.len() && (s[i] == b'e' || s[i] == b'E') {
        let mut j = i + 1;
        if j < s.len() && (s[j] == b'+' || s[j] == b'-') {
            j += 1;
        }
        if j < s.len() && s[j].is_ascii_digit() {
            while j < s.len() && s[j].is_ascii_digit() {
                j += 1;
            }
            i = j;
        }
    }
    let text = std::str::from_utf8(&s[start..i]).unwrap_or("0");
    (text.parse::<f64>().unwrap_or(0.0), i)
}

/// Dias desde 1970-01-01 (algoritmo de calendário gregoriano proléptico).
pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `gmtime` em UTC. `None` se o ano não cabe em `int` (EOVERFLOW).
pub(crate) fn tm_from_epoch(t: i64) -> Option<Tm> {
    let days = t.div_euclid(86_400);
    let secs = t.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    let year = y - 1900;
    if year < i32::MIN as i64 || year > i32::MAX as i64 {
        return None;
    }
    let yday = days - days_from_civil(y, 1, 1);
    Some(Tm {
        sec: (secs % 60) as i32,
        min: ((secs / 60) % 60) as i32,
        hour: (secs / 3600) as i32,
        mday: d as i32,
        mon: (m - 1) as i32,
        year: year as i32,
        wday: (days + 4).rem_euclid(7) as i32,
        yday: yday as i32,
    })
}

const WDAY_FULL: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const MONTH_FULL: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// `strftime` no locale C para o subconjunto de conversões listado abaixo.
/// Conversão fora do subconjunto → `Err` (não é inventada).
pub(crate) fn format_tm(
    fmt: &[u8],
    tm: &Tm,
    gmtoff: i64,
    zone: &[u8],
) -> std::result::Result<Vec<u8>, String> {
    let mut out = String::new();
    let year = tm.year as i64 + 1900;
    let hour12 = if tm.hour % 12 == 0 { 12 } else { tm.hour % 12 };
    let wd = tm.wday.rem_euclid(7) as usize;
    let mo = tm.mon.rem_euclid(12) as usize;
    let mut i = 0;
    while i < fmt.len() {
        let c = fmt[i];
        if c != b'%' {
            out.push(c as char);
            i += 1;
            continue;
        }
        i += 1;
        let Some(&spec) = fmt.get(i) else {
            return Err("strftime: '%' no fim do formato".into());
        };
        i += 1;
        match spec {
            b'%' => out.push('%'),
            b'n' => out.push('\n'),
            b't' => out.push('\t'),
            b'Y' => out.push_str(&year.to_string()),
            b'C' => out.push_str(&format!("{:02}", year.div_euclid(100))),
            b'y' => out.push_str(&format!("{:02}", year.rem_euclid(100))),
            b'm' => out.push_str(&format!("{:02}", mo + 1)),
            b'd' => out.push_str(&format!("{:02}", tm.mday)),
            b'e' => out.push_str(&format!("{:2}", tm.mday)),
            b'H' => out.push_str(&format!("{:02}", tm.hour)),
            b'I' => out.push_str(&format!("{:02}", hour12)),
            b'M' => out.push_str(&format!("{:02}", tm.min)),
            b'S' => out.push_str(&format!("{:02}", tm.sec)),
            b'j' => out.push_str(&format!("{:03}", tm.yday + 1)),
            b'p' => out.push_str(if tm.hour < 12 { "AM" } else { "PM" }),
            b'a' => out.push_str(&WDAY_FULL[wd][..3]),
            b'A' => out.push_str(WDAY_FULL[wd]),
            b'b' | b'h' => out.push_str(&MONTH_FULL[mo][..3]),
            b'B' => out.push_str(MONTH_FULL[mo]),
            b'u' => out.push_str(&(if wd == 0 { 7 } else { wd }).to_string()),
            b'w' => out.push_str(&wd.to_string()),
            b'F' => out.push_str(&format!("{year}-{:02}-{:02}", mo + 1, tm.mday)),
            b'T' => out.push_str(&format!("{:02}:{:02}:{:02}", tm.hour, tm.min, tm.sec)),
            b'R' => out.push_str(&format!("{:02}:{:02}", tm.hour, tm.min)),
            b'D' => out.push_str(&format!(
                "{:02}/{:02}/{:02}",
                mo + 1,
                tm.mday,
                year.rem_euclid(100)
            )),
            b'z' => {
                let sign = if gmtoff < 0 { '-' } else { '+' };
                let mins = gmtoff.abs() / 60;
                out.push_str(&format!("{sign}{:02}{:02}", mins / 60, mins % 60));
            }
            b'Z' => out.push_str(&String::from_utf8_lossy(zone)),
            other => {
                return Err(format!(
                    "strftime: conversão %{} fora do subconjunto modelado",
                    other as char
                ))
            }
        }
    }
    Ok(out.into_bytes())
}

/// Caracteres ASCII de um `wchar_t` (4 bytes); `None` se não for ASCII.
fn wc_to_ascii(w: u32) -> Option<u8> {
    (w < 0x80).then_some(w as u8)
}

impl Runtime {
    /// Offsets de `tm_gmtoff` e `tm_zone` para a ABI (bionic LP64 e LP32).
    fn tm_tail_offsets(&self) -> (u64, u64) {
        // LP32: gmtoff (long, 4 bytes) em 36, zone em 40.
        // LP64: gmtoff (long, 8 bytes) em 40 (alinhado), zone em 48.
        let off_gmtoff = if self.abi == Abi::Arm { 36 } else { 40 };
        let off_zone = off_gmtoff + self.abi.pointer_size() as u64;
        (off_gmtoff, off_zone)
    }

    /// Reads `time_t` using the ABI width (4-byte `i32` on LP32 ARM, 8-byte `i64` on LP64).
    fn read_time_t(&mut self, addr: u64) -> Result<i64> {
        if self.abi == Abi::Arm {
            let b: [u8; 4] = self
                .read(addr, 4)?
                .try_into()
                .map_err(|_| ioerr("time_t"))?;
            Ok(i64::from(i32::from_le_bytes(b)))
        } else {
            let b: [u8; 8] = self
                .read(addr, 8)?
                .try_into()
                .map_err(|_| ioerr("time_t"))?;
            Ok(i64::from_le_bytes(b))
        }
    }

    /// Writes `time_t` using the ABI width (4-byte `i32` on LP32 ARM, 8-byte `i64` on LP64).
    fn write_time_t(&mut self, addr: u64, secs: i64) -> Result<()> {
        if self.abi == Abi::Arm {
            self.write(addr, &(secs as i32).to_le_bytes())
        } else {
            self.write(addr, &secs.to_le_bytes())
        }
    }

    /// Writes `struct timespec` (`tv_sec`, `tv_nsec`) using the ABI width.
    fn write_timespec(&mut self, addr: u64, secs: i64, nsec: u32) -> Result<()> {
        if self.abi == Abi::Arm {
            let mut out = [0u8; 8];
            out[0..4].copy_from_slice(&(secs as i32).to_le_bytes());
            out[4..8].copy_from_slice(&(nsec as i32).to_le_bytes());
            self.write(addr, &out)
        } else {
            let mut out = [0u8; 16];
            out[0..8].copy_from_slice(&secs.to_le_bytes());
            out[8..16].copy_from_slice(&i64::from(nsec).to_le_bytes());
            self.write(addr, &out)
        }
    }

    fn read_tm(&mut self, addr: u64) -> Result<Tm> {
        let b = self.read(addr, 36)?;
        let f = |i: usize| i32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
        Ok(Tm {
            sec: f(0),
            min: f(1),
            hour: f(2),
            mday: f(3),
            mon: f(4),
            year: f(5),
            wday: f(6),
            yday: f(7),
        })
    }

    fn write_tm(&mut self, addr: u64, tm: &Tm, gmtoff: i64, zone_ptr: u64) -> Result<()> {
        let fields = [
            tm.sec, tm.min, tm.hour, tm.mday, tm.mon, tm.year, tm.wday, tm.yday, 0,
        ];
        let mut bytes = Vec::with_capacity(36);
        for f in fields {
            bytes.extend_from_slice(&f.to_le_bytes());
        }
        self.write(addr, &bytes)?;
        let (off_g, off_z) = self.tm_tail_offsets();
        if self.abi == Abi::Arm {
            self.write(addr + off_g, &(gmtoff as i32).to_le_bytes())?;
        } else {
            self.write(addr + off_g, &gmtoff.to_le_bytes())?;
        }
        self.write_word(addr + off_z, zone_ptr)
    }

    fn utc_zone_ptr(&mut self) -> Result<u64> {
        if let Some(p) = self.libc.utc_zone {
            return Ok(p);
        }
        let p = self.alloc_bytes(b"UTC\0")?;
        self.libc.utc_zone = Some(p);
        Ok(p)
    }

    fn self_handle(&mut self) -> Result<u64> {
        if let Some(p) = self.libc.self_handle {
            return Ok(p);
        }
        let p = self.allocate(16)?;
        self.libc.self_handle = Some(p);
        Ok(p)
    }

    /// Símbolos novos do módulo. `None` = não é deste módulo (segue o shim).
    pub(super) fn libc_more(&mut self, name: &str, a: &[u64]) -> Result<Option<Return>> {
        let int_ret = |v: i64| {
            Some(Return {
                bits: v as u64,
                fp_bits: None,
            })
        };
        let r = match name {
            "mbtowc" => {
                // (wchar_t *pwc, const char *s, size_t n)
                if a[1] == 0 {
                    return Ok(int_ret(0));
                }
                if a[2] == 0 {
                    return Ok(int_ret(-1));
                }
                let b = self.read(a[1], 1)?[0];
                match b {
                    0 => {
                        if a[0] != 0 {
                            self.write(a[0], &0u32.to_le_bytes())?;
                        }
                        int_ret(0)
                    }
                    b if b < 0x80 => {
                        if a[0] != 0 {
                            self.write(a[0], &u32::from(b).to_le_bytes())?;
                        }
                        int_ret(1)
                    }
                    _ => {
                        self.set_errno(EILSEQ)?;
                        int_ret(-1)
                    }
                }
            }
            "mbstowcs" => {
                // (wchar_t *dst, const char *src, size_t n)
                let src = self.c_string(a[1])?;
                if src.iter().any(|b| *b >= 0x80) {
                    self.set_errno(EILSEQ)?;
                    return Ok(int_ret(-1));
                }
                let count = src.len() as u64;
                if a[0] == 0 {
                    return Ok(int_ret(count as i64));
                }
                {
                    let n = count.min(a[2]) as usize;
                    let mut out = Vec::with_capacity(n * 4 + 4);
                    for b in &src[..n] {
                        out.extend_from_slice(&u32::from(*b).to_le_bytes());
                    }
                    if (n as u64) < a[2] && n == src.len() {
                        out.extend_from_slice(&0u32.to_le_bytes());
                    }
                    self.write(a[0], &out)?;
                }
                int_ret(count.min(a[2]) as i64)
            }
            "wcstombs" => {
                // (char *dst, const wchar_t *src, size_t n)
                let mut chars = Vec::new();
                let mut i = 0u64;
                loop {
                    let w = u32::from_le_bytes(
                        self.read(a[1] + i * 4, 4)?
                            .try_into()
                            .map_err(|_| ioerr("wchar read"))?,
                    );
                    if w == 0 {
                        break;
                    }
                    let Some(c) = wc_to_ascii(w) else {
                        self.set_errno(EILSEQ)?;
                        return Ok(int_ret(-1));
                    };
                    chars.push(c);
                    i += 1;
                    if i > 1 << 20 {
                        return Err(RdError::new("NATIVE_MEMORY", "wcstombs sem terminador"));
                    }
                }
                let count = chars.len() as u64;
                if a[0] == 0 {
                    return Ok(int_ret(count as i64));
                }
                {
                    let n = count.min(a[2]) as usize;
                    let mut out = chars[..n].to_vec();
                    if (n as u64) < a[2] && n == chars.len() {
                        out.push(0);
                    }
                    self.write(a[0], &out)?;
                }
                int_ret(count.min(a[2]) as i64)
            }
            "iswspace" => int_ret(i64::from(matches!(a[0] as u32, 9..=13 | 32))),
            "strtol" | "strtoll" => {
                // (const char *s, char **end, int base)
                let base = a[2] as u32 as i32;
                if base != 0 && !(2..=36).contains(&base) {
                    self.set_errno(EINVAL)?;
                    return Ok(int_ret(0));
                }
                let s = self.c_string(a[0])?;
                let bits32 = name == "strtol" && self.abi == Abi::Arm;
                let p = parse_signed(&s, base, bits32);
                if p.overflow {
                    self.set_errno(ERANGE)?;
                }
                if a[1] != 0 {
                    // Sem conversão, *end = nptr (C99 7.22.1.4).
                    let end = if p.end == 0 {
                        a[0]
                    } else {
                        a[0] + p.end as u64
                    };
                    self.write_word(a[1], end)?;
                }
                int_ret(p.value)
            }
            "atof" => {
                let s = self.c_string(a[0])?;
                let (v, _) = parse_double_prefix(&s);
                let bits = v.to_bits();
                Some(match self.abi {
                    // Android armeabi-v7a is softfp: doubles return in r0:r1.
                    Abi::Arm => Return {
                        bits,
                        fp_bits: None,
                    },
                    _ => Return {
                        bits: 0,
                        fp_bits: Some(bits),
                    },
                })
            }
            "time" => {
                let secs = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_err(|_| ioerr("relógio anterior a 1970"))?
                    .as_secs() as i64;
                if a[0] != 0 {
                    self.write_time_t(a[0], secs)?;
                }
                int_ret(if self.abi == Abi::Arm {
                    i64::from(secs as i32)
                } else {
                    secs
                })
            }
            "gmtime_r" | "localtime_r" => {
                // (const time_t *t, struct tm *result): ambos em UTC.
                let t = self.read_time_t(a[0])?;
                match tm_from_epoch(t) {
                    Some(tm) => {
                        let z = self.utc_zone_ptr()?;
                        self.write_tm(a[1], &tm, 0, z)?;
                        Some(Return {
                            bits: a[1],
                            fp_bits: None,
                        })
                    }
                    None => {
                        self.set_errno(EOVERFLOW)?;
                        Some(Return {
                            bits: 0,
                            fp_bits: None,
                        })
                    }
                }
            }
            "strftime" => {
                // (char *s, size_t max, const char *fmt, const struct tm *tm)
                let fmt = self.c_string(a[2])?;
                let tm = self.read_tm(a[3])?;
                let (off_g, off_z) = self.tm_tail_offsets();
                let gmtoff = if self.abi == Abi::Arm {
                    i32::from_le_bytes(
                        self.read(a[3] + off_g, 4)?
                            .try_into()
                            .map_err(|_| ioerr("gmtoff"))?,
                    ) as i64
                } else {
                    i64::from_le_bytes(
                        self.read(a[3] + off_g, 8)?
                            .try_into()
                            .map_err(|_| ioerr("gmtoff"))?,
                    )
                };
                let zone_ptr = self.read_word(a[3] + off_z)?;
                let zone = if zone_ptr == 0 {
                    Vec::new()
                } else {
                    self.c_string(zone_ptr)?
                };
                let text = format_tm(&fmt, &tm, gmtoff, &zone).map_err(|e| {
                    RdError::new("NOT_IMPLEMENTED", format!("native import strftime: {e}"))
                })?;
                if (text.len() as u64) < a[1] {
                    let mut out = text.clone();
                    out.push(0);
                    self.write(a[0], &out)?;
                    int_ret(text.len() as i64)
                } else {
                    int_ret(0)
                }
            }
            "usleep" => {
                let us = a[0] as u32 as u64;
                if us > MAX_USLEEP_US {
                    return Err(RdError::new(
                        "NATIVE_TIMEOUT",
                        format!("usleep({us}) acima do teto de {MAX_USLEEP_US} µs"),
                    ));
                }
                std::thread::sleep(Duration::from_micros(us));
                int_ret(0)
            }
            "getcwd" => {
                // (char *buf, size_t size): cwd de processo de app = "/".
                if a[1] < 2 {
                    self.set_errno(ERANGE)?;
                    return Ok(int_ret(0));
                }
                let dst = if a[0] == 0 { self.allocate(2)? } else { a[0] };
                self.write(dst, b"/\0")?;
                Some(Return {
                    bits: dst,
                    fp_bits: None,
                })
            }
            "inet_pton" => {
                // (int af, const char *src, void *dst)
                let src = self.c_string(a[1])?;
                let text = String::from_utf8_lossy(&src).to_string();
                match a[0] as u32 as i32 {
                    2 => match text.parse::<std::net::Ipv4Addr>() {
                        Ok(ip) => {
                            self.write(a[2], &ip.octets())?;
                            int_ret(1)
                        }
                        Err(_) => int_ret(0),
                    },
                    10 => match text.parse::<std::net::Ipv6Addr>() {
                        Ok(ip) => {
                            self.write(a[2], &ip.octets())?;
                            int_ret(1)
                        }
                        Err(_) => int_ret(0),
                    },
                    _ => {
                        self.set_errno(EAFNOSUPPORT)?;
                        int_ret(-1)
                    }
                }
            }
            "pthread_self" => Some(Return {
                bits: self.self_handle()?,
                fp_bits: None,
            }),
            "pthread_mutexattr_init"
            | "pthread_mutexattr_destroy"
            | "pthread_mutexattr_settype" => {
                // Tipo do mutex não é guardado: thread única, sem contenção.
                int_ret(0)
            }
            "pthread_rwlock_tryrdlock" | "pthread_rwlock_trywrlock" => int_ret(0),
            "sem_init" => {
                // (sem_t *sem, int pshared, unsigned value)
                let value = a[2] as u32;
                if value > SEM_VALUE_MAX {
                    self.set_errno(EINVAL)?;
                    return Ok(int_ret(-1));
                }
                self.libc.sems.insert(a[0], value);
                int_ret(0)
            }
            "sem_destroy" => {
                if self.libc.sems.remove(&a[0]).is_none() {
                    self.set_errno(EINVAL)?;
                    return Ok(int_ret(-1));
                }
                int_ret(0)
            }
            "sem_post" => match self.libc.sems.get(&a[0]).copied() {
                None => {
                    self.set_errno(EINVAL)?;
                    int_ret(-1)
                }
                Some(v) if v >= SEM_VALUE_MAX => {
                    self.set_errno(EOVERFLOW)?;
                    int_ret(-1)
                }
                Some(v) => {
                    self.libc.sems.insert(a[0], v + 1);
                    int_ret(0)
                }
            },
            "sem_wait" => match self.libc.sems.get(&a[0]).copied() {
                None => {
                    self.set_errno(EINVAL)?;
                    int_ret(-1)
                }
                Some(0) => {
                    // Bloquearia para sempre: não há outra thread para postar.
                    return Err(RdError::new(
                        "NATIVE_DEADLOCK",
                        "sem_wait com valor 0 em runtime de thread única",
                    ));
                }
                Some(v) => {
                    self.libc.sems.insert(a[0], v - 1);
                    int_ret(0)
                }
            },
            "sem_trywait" => match self.libc.sems.get(&a[0]).copied() {
                None => {
                    self.set_errno(EINVAL)?;
                    int_ret(-1)
                }
                Some(0) => {
                    self.set_errno(EAGAIN)?;
                    int_ret(-1)
                }
                Some(v) => {
                    self.libc.sems.insert(a[0], v - 1);
                    int_ret(0)
                }
            },
            "sem_timedwait" => match self.libc.sems.get(&a[0]).copied() {
                None => {
                    self.set_errno(EINVAL)?;
                    int_ret(-1)
                }
                Some(0) => {
                    // Ninguém posta: o prazo expira (ETIMEDOUT é o resultado real).
                    self.set_errno(ETIMEDOUT)?;
                    int_ret(-1)
                }
                Some(v) => {
                    self.libc.sems.insert(a[0], v - 1);
                    int_ret(0)
                }
            },
            "sem_getvalue" => match self.libc.sems.get(&a[0]).copied() {
                None => {
                    self.set_errno(EINVAL)?;
                    int_ret(-1)
                }
                Some(v) => {
                    if a[1] != 0 {
                        self.write(a[1], &(v as i32).to_le_bytes())?;
                    }
                    int_ret(0)
                }
            },
            "__read_chk" => {
                // (int fd, void *buf, size_t count, size_t bufsize)
                if a[2] > a[3] {
                    return Err(RdError::new("NATIVE_ABORT", "__read_chk: count > bufsize"));
                }
                // Sem tabela de fds: o mesmo resultado de `read` (EBADF).
                self.set_errno(9)?;
                int_ret(-1)
            }
            "__ctype_get_mb_cur_max" => int_ret(1),
            // Destrutores TLS não rodam neste shim (um único thread de guest).
            "__cxa_thread_atexit_impl" => int_ret(0),
            "pthread_attr_init" => {
                // Bionic sizeof(pthread_attr_t): 40 bytes on LP32 (armeabi-v7a),
                // 56 bytes on LP64 (arm64-v8a / x86_64).
                if a[0] != 0 {
                    let sz = if self.abi == Abi::Arm { 40 } else { 56 };
                    self.write(a[0], &vec![0u8; sz])?;
                }
                int_ret(0)
            }
            "pthread_attr_destroy"
            | "pthread_attr_setdetachstate"
            | "pthread_attr_setstacksize"
            | "pthread_condattr_init"
            | "pthread_condattr_destroy"
            | "pthread_condattr_setclock" => int_ret(0),
            "sigemptyset" => {
                if self.abi == Abi::Arm {
                    self.write(a[0], &0u32.to_le_bytes())?;
                } else {
                    self.write(a[0], &0u64.to_le_bytes())?;
                }
                int_ret(0)
            }
            "sigfillset" => {
                if self.abi == Abi::Arm {
                    self.write(a[0], &u32::MAX.to_le_bytes())?;
                } else {
                    self.write(a[0], &u64::MAX.to_le_bytes())?;
                }
                int_ret(0)
            }
            "sigaddset" | "sigdelset" | "sigismember" => {
                // Bionic sigset_t: 4 bytes (signals 1..=32) on LP32, 8 bytes (1..=64) on LP64.
                let max_sig: u32 = if self.abi == Abi::Arm { 32 } else { 64 };
                let sig = a[1] as u32;
                if !(1..=max_sig).contains(&sig) {
                    self.set_errno(EINVAL)?;
                    return Ok(int_ret(-1));
                }
                let bit = 1u64 << (sig - 1);
                let mut set = if self.abi == Abi::Arm {
                    let b = self.read(a[0], 4)?;
                    u64::from(u32::from_le_bytes(b.try_into().unwrap_or([0; 4])))
                } else {
                    let b = self.read(a[0], 8)?;
                    u64::from_le_bytes(b.try_into().unwrap_or([0; 8]))
                };
                match name {
                    "sigaddset" => {
                        set |= bit;
                        if self.abi == Abi::Arm {
                            self.write(a[0], &(set as u32).to_le_bytes())?;
                        } else {
                            self.write(a[0], &set.to_le_bytes())?;
                        }
                        int_ret(0)
                    }
                    "sigdelset" => {
                        set &= !bit;
                        if self.abi == Abi::Arm {
                            self.write(a[0], &(set as u32).to_le_bytes())?;
                        } else {
                            self.write(a[0], &set.to_le_bytes())?;
                        }
                        int_ret(0)
                    }
                    _ => int_ret(i64::from(set & bit != 0)),
                }
            }
            "sigprocmask" | "pthread_sigmask" => {
                // (how, set, oldset): nenhum sinal é bloqueado de fato.
                if a[2] != 0 {
                    if self.abi == Abi::Arm {
                        self.write(a[2], &0u32.to_le_bytes())?;
                    } else {
                        self.write(a[2], &0u64.to_le_bytes())?;
                    }
                }
                int_ret(0)
            }
            "sigaction" => {
                // Bionic sizeof(struct sigaction): 16 bytes on LP32, 32 bytes on LP64.
                if a[2] != 0 {
                    let sz = if self.abi == Abi::Arm { 16 } else { 32 };
                    self.write(a[2], &vec![0u8; sz])?;
                }
                int_ret(0)
            }
            "getuid" | "geteuid" | "getgid" | "getegid" => int_ret(1000),
            "getppid" => int_ret(1),
            "sysconf" => {
                // Valores Linux: _SC_CLK_TCK=2, _SC_OPEN_MAX=4, _SC_PAGESIZE=30, _SC_NPROCESSORS_CONF=83, _SC_NPROCESSORS_ONLN=84.
                let v = match a[0] {
                    2 => 100,
                    4 => 1024,
                    30 => 4096,
                    83 | 84 => 1,
                    _ => -1,
                };
                int_ret(v)
            }
            "uname" => {
                // struct utsname: 6 campos de 65 bytes.
                let machine = match self.abi {
                    crate::elf::Abi::X86_64 => "x86_64",
                    crate::elf::Abi::Arm64 => "aarch64",
                    crate::elf::Abi::Arm => "armv8l",
                };
                let fields = ["Linux", "localhost", "5.10.0", "#1", machine, "(none)"];
                let mut buf = vec![0u8; 65 * 6];
                for (i, f) in fields.iter().enumerate() {
                    buf[i * 65..i * 65 + f.len()].copy_from_slice(f.as_bytes());
                }
                self.write(a[0], &buf)?;
                int_ret(0)
            }
            "gettimeofday" => {
                if a[0] != 0 {
                    let d = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_err(|_| ioerr("relógio anterior a 1970"))?;
                    // `struct timeval` has the same two-word ABI layout as `struct timespec`
                    // (8 bytes on LP32 ARM, 16 bytes on LP64).
                    self.write_timespec(a[0], d.as_secs() as i64, d.subsec_micros())?;
                }
                int_ret(0)
            }
            "clock_gettime" => {
                // (clockid, timespec*): CLOCK_REALTIME e MONOTONIC usam o mesmo relógio aqui.
                let d = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_err(|_| ioerr("relógio anterior a 1970"))?;
                self.write_timespec(a[1], d.as_secs() as i64, d.subsec_nanos())?;
                int_ret(0)
            }
            "getentropy" => {
                // (buf, len): len máximo 256, como a libc.
                if a[1] > 256 {
                    self.set_errno(EINVAL)?;
                    return Ok(int_ret(-1));
                }
                let mut buf = vec![0u8; a[1] as usize];
                getrandom::fill(&mut buf).map_err(ioerr)?;
                self.write(a[0], &buf)?;
                int_ret(0)
            }
            "setlocale" => {
                // Só o locale C/POSIX existe. "" resolve para C.
                if a[1] != 0 {
                    let req = self.c_string(a[1])?;
                    if !(req.is_empty() || req == b"C" || req == b"POSIX") {
                        return Ok(int_ret(0));
                    }
                }
                if self.libc.c_locale == 0 {
                    self.libc.c_locale = self.alloc_bytes(b"C\0")?;
                }
                int_ret(self.libc.c_locale as i64)
            }
            "strtod" => {
                // (const char *s, char **end)
                let s = self.c_string(a[0])?;
                let (v, used) = parse_double_prefix(&s);
                if a[1] != 0 {
                    self.write_word(a[1], a[0] + used as u64)?;
                }
                let bits = v.to_bits();
                Some(match self.abi {
                    Abi::Arm => Return {
                        bits,
                        fp_bits: None,
                    },
                    _ => Return {
                        bits: 0,
                        fp_bits: Some(bits),
                    },
                })
            }
            "strtoul" | "strtoull" => {
                // Sem sinal: overflow satura em ULONG_MAX/ULLONG_MAX; "-x" vira complemento.
                let base = a[2] as u32 as i32;
                if base != 0 && !(2..=36).contains(&base) {
                    self.set_errno(EINVAL)?;
                    return Ok(int_ret(0));
                }
                let s = self.c_string(a[0])?;
                let bits32 = name == "strtoul" && self.abi == Abi::Arm;
                let p = parse_unsigned(&s, base, bits32);
                if p.overflow {
                    self.set_errno(ERANGE)?;
                }
                if a[1] != 0 {
                    let end = if p.end == 0 {
                        a[0]
                    } else {
                        a[0] + p.end as u64
                    };
                    self.write_word(a[1], end)?;
                }
                Some(Return {
                    bits: p.value,
                    fp_bits: None,
                })
            }
            "strcasecmp" | "strncasecmp" => {
                let (x, y, limit) = if name == "strncasecmp" {
                    let limit = a[2] as usize;
                    if limit == 0 {
                        return Ok(int_ret(0));
                    }
                    (
                        self.c_string_bounded(a[0], limit)?,
                        self.c_string_bounded(a[1], limit)?,
                        limit,
                    )
                } else {
                    (self.c_string(a[0])?, self.c_string(a[1])?, usize::MAX)
                };
                let mut diff = 0i64;
                for i in 0..limit {
                    let cx = x.get(i).copied().unwrap_or(0).to_ascii_lowercase();
                    let cy = y.get(i).copied().unwrap_or(0).to_ascii_lowercase();
                    if cx != cy || cx == 0 {
                        diff = i64::from(cx) - i64::from(cy);
                        break;
                    }
                }
                int_ret(diff)
            }
            "strnlen" => {
                let s = self.c_string_bounded(a[0], a[1] as usize)?;
                int_ret(s.len() as i64)
            }
            "strcspn" | "strspn" | "strpbrk" => {
                let s = self.c_string(a[0])?;
                let set = self.c_string(a[1])?;
                let hit = |c: &u8| set.contains(c);
                match name {
                    "strcspn" => int_ret(s.iter().position(hit).unwrap_or(s.len()) as i64),
                    "strspn" => int_ret(s.iter().position(|c| !hit(c)).unwrap_or(s.len()) as i64),
                    _ => match s.iter().position(hit) {
                        Some(i) => Some(Return {
                            bits: a[0] + i as u64,
                            fp_bits: None,
                        }),
                        None => int_ret(0),
                    },
                }
            }
            "memrchr" => {
                // (const void *s, int c, size_t n)
                let n = a[2] as usize;
                let bytes = self.read(a[0], n)?;
                let c = a[1] as u8;
                match bytes.iter().rposition(|&b| b == c) {
                    Some(i) => Some(Return {
                        bits: a[0] + i as u64,
                        fp_bits: None,
                    }),
                    None => int_ret(0),
                }
            }
            "strlcpy" => {
                // (char *dst, const char *src, size_t size): devolve strlen(src).
                let src = self.c_string(a[1])?;
                if a[2] > 0 {
                    let n = src.len().min(a[2] as usize - 1);
                    let mut out = src[..n].to_vec();
                    out.push(0);
                    self.write(a[0], &out)?;
                }
                int_ret(src.len() as i64)
            }
            "strcat" | "__strcat_chk" => {
                // (char *dst, const char *src[, size_t dstlen])
                let dst_len = self.c_string(a[0])?.len() as u64;
                let mut src = self.c_string(a[1])?;
                if name == "__strcat_chk" {
                    let needed = dst_len
                        .checked_add(src.len() as u64)
                        .and_then(|v| v.checked_add(1));
                    if needed.is_none_or(|v| v > a[2]) {
                        return Err(RdError::new("NATIVE_ABORT", "__strcat_chk: dstlen"));
                    }
                }
                src.push(0);
                let target = a[0].checked_add(dst_len).ok_or_else(|| {
                    RdError::new("NATIVE_MEMORY", format!("{name}: address overflow"))
                })?;
                self.write(target, &src)?;
                Some(Return {
                    bits: a[0],
                    fp_bits: None,
                })
            }
            "strncat" => {
                // (char *dst, const char *src, size_t n)
                let dst_len = self.c_string(a[0])?.len() as u64;
                let mut out = self.c_string_bounded(a[1], a[2] as usize)?;
                out.push(0);
                let target = a[0]
                    .checked_add(dst_len)
                    .ok_or_else(|| RdError::new("NATIVE_MEMORY", "strncat: address overflow"))?;
                self.write(target, &out)?;
                Some(Return {
                    bits: a[0],
                    fp_bits: None,
                })
            }
            "__strncpy_chk" | "__strncpy_chk2" => {
                // (dst, src, n, dstlen[, srclen]): strncpy com checagem de tamanho do destino (e origem em _chk2).
                let n = a[2];
                if n > a[3] {
                    return Err(RdError::new("NATIVE_ABORT", format!("{name}: n > dstlen")));
                }
                let n_usize = usize::try_from(n).map_err(|_| {
                    RdError::new("NATIVE_MEMORY", format!("{name} exceeds 16 MiB limit"))
                })?;
                if n_usize > MAX_NATIVE_COPY {
                    return Err(RdError::new(
                        "NATIVE_MEMORY",
                        format!("{name} exceeds 16 MiB limit"),
                    ));
                }
                let src = self.c_string_bounded(a[1], n_usize)?;
                if name == "__strncpy_chk2" {
                    let read_len = if src.len() < n_usize {
                        src.len() as u64 + 1
                    } else {
                        n
                    };
                    if read_len > a[4] {
                        return Err(RdError::new(
                            "NATIVE_ABORT",
                            "__strncpy_chk2: read exceeds srclen",
                        ));
                    }
                }
                if n_usize > 0 {
                    let mut out = vec![0u8; n_usize];
                    out[..src.len()].copy_from_slice(&src);
                    self.write(a[0], &out)?;
                }
                Some(Return {
                    bits: a[0],
                    fp_bits: None,
                })
            }
            "__strcpy_chk" => {
                // (dst, src, dstlen)
                let src = self.c_string(a[1])?;
                if src.len() as u64 + 1 > a[2] {
                    return Err(RdError::new("NATIVE_ABORT", "__strcpy_chk: dstlen"));
                }
                let mut out = src;
                out.push(0);
                self.write(a[0], &out)?;
                Some(Return {
                    bits: a[0],
                    fp_bits: None,
                })
            }
            "__strlcpy_chk" => {
                // (dst, src, size, dstlen)
                if a[2] > a[3] {
                    return Err(RdError::new("NATIVE_ABORT", "__strlcpy_chk: size > dstlen"));
                }
                let src = self.c_string(a[1])?;
                if a[2] > 0 {
                    let n = src.len().min(a[2] as usize - 1);
                    let mut out = src[..n].to_vec();
                    out.push(0);
                    self.write(a[0], &out)?;
                }
                int_ret(src.len() as i64)
            }
            "__strncat_chk" => {
                // (dst, src, n, dstlen)
                let dst_len = self.c_string(a[0])?.len() as u64;
                let n = usize::try_from(a[2]).unwrap_or(usize::MAX);
                let src = self.c_string_bounded(a[1], n)?;
                let needed = dst_len
                    .checked_add(src.len() as u64)
                    .and_then(|v| v.checked_add(1));
                if needed.is_none_or(|v| v > a[3]) {
                    return Err(RdError::new("NATIVE_ABORT", "__strncat_chk: dstlen"));
                }
                let mut out = src;
                out.push(0);
                let target = a[0]
                    .checked_add(dst_len)
                    .ok_or_else(|| RdError::new("NATIVE_MEMORY", "__strncat_chk: overflow"))?;
                self.write(target, &out)?;
                Some(Return {
                    bits: a[0],
                    fp_bits: None,
                })
            }
            "__strrchr_chk" => {
                // (s, c, slen): como strrchr; c == 0 aponta para o NUL final.
                let s = self.c_string(a[0])?;
                if s.len() as u64 >= a[2] {
                    return Err(RdError::new(
                        "NATIVE_ABORT",
                        "__strrchr_chk: buffer overflow",
                    ));
                }
                let c = a[1] as u8;
                let at = if c == 0 {
                    Some(s.len())
                } else {
                    s.iter().rposition(|&b| b == c)
                };
                match at {
                    Some(i) => Some(Return {
                        bits: a[0] + i as u64,
                        fp_bits: None,
                    }),
                    None => int_ret(0),
                }
            }
            "__FD_SET_chk" | "__FD_CLR_chk" | "__FD_ISSET_chk" => {
                // (fd, set, setsize): fd_set é um bitmap; setsize é o tamanho em bytes.
                let fd = a[0];
                let byte_idx = fd / 8;
                if byte_idx >= a[2] {
                    return Err(RdError::new(
                        "NATIVE_ABORT",
                        format!("{name}: fd fora do fd_set"),
                    ));
                }
                let addr = a[1].checked_add(byte_idx).ok_or_else(|| {
                    RdError::new("NATIVE_MEMORY", format!("{name}: address overflow"))
                })?;
                let bit = 1u8 << (fd % 8);
                let cur = self.read(addr, 1)?[0];
                match name {
                    "__FD_SET_chk" => {
                        self.write(addr, &[cur | bit])?;
                        int_ret(0)
                    }
                    "__FD_CLR_chk" => {
                        self.write(addr, &[cur & !bit])?;
                        int_ret(0)
                    }
                    _ => int_ret(i64::from(cur & bit != 0)),
                }
            }
            "__sched_cpucount" => {
                // (setsize, cpuset): contagem de bits.
                let bytes = self.read(a[1], a[0] as usize)?;
                let n: u32 = bytes.iter().map(|b| b.count_ones()).sum();
                int_ret(i64::from(n))
            }
            "__libc_current_sigrtmin" => int_ret(32),
            "__pread_chk" => {
                // Mesmo resultado de `pread` sem tabela de fds: EBADF.
                if a[2] > a[4] {
                    return Err(RdError::new("NATIVE_ABORT", "__pread_chk: count > bufsize"));
                }
                self.set_errno(9)?;
                int_ret(-1)
            }
            _ => None,
        };
        Ok(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strtol_matches_c_for_common_inputs() {
        assert_eq!(
            parse_long(b"  -42xyz", 10),
            LongParse {
                value: -42,
                end: 5,
                overflow: false
            }
        );
        assert_eq!(parse_long(b"0x1fz", 0).value, 0x1f);
        assert_eq!(parse_long(b"0x1fz", 0).end, 4);
        assert_eq!(parse_long(b"017", 0).value, 0o17);
        assert_eq!(
            parse_long(b"0xg", 0),
            LongParse {
                value: 0,
                end: 1,
                overflow: false
            }
        );
        assert_eq!(
            parse_long(b"zz", 10),
            LongParse {
                value: 0,
                end: 0,
                overflow: false
            }
        );
        assert_eq!(parse_long(b"z", 36).value, 35);
    }

    #[test]
    fn strtol_saturates_on_overflow() {
        let hi = parse_long(b"99999999999999999999999", 10);
        assert!(hi.overflow);
        assert_eq!(hi.value, i64::MAX);
        let lo = parse_long(b"-99999999999999999999999", 10);
        assert!(lo.overflow);
        assert_eq!(lo.value, i64::MIN);
        assert_eq!(parse_long(b"-9223372036854775808", 10).value, i64::MIN);
        assert!(!parse_long(b"-9223372036854775808", 10).overflow);
    }

    #[test]
    fn strtod_prefix_consumes_longest_decimal() {
        assert_eq!(parse_double_prefix(b"  3.25e2abc"), (325.0, 8));
        assert_eq!(parse_double_prefix(b"-.5"), (-0.5, 3));
        assert_eq!(parse_double_prefix(b"1e"), (1.0, 1));
        assert_eq!(parse_double_prefix(b"abc"), (0.0, 0));
    }

    #[test]
    fn civil_calendar_known_dates() {
        // 2000-03-01 00:00:00 UTC = 951868800
        let t = tm_from_epoch(951_868_800).unwrap();
        assert_eq!((t.year + 1900, t.mon + 1, t.mday), (2000, 3, 1));
        assert_eq!(t.wday, 3, "2000-03-01 foi quarta-feira");
        assert_eq!(
            t.yday, 60,
            "ano bissexto: 31 + 29 dias antes de março (0-based)"
        );
        // 1970-01-01 foi quinta-feira.
        let e = tm_from_epoch(0).unwrap();
        assert_eq!((e.year, e.mon, e.mday, e.wday, e.yday), (70, 0, 1, 4, 0));
        // Negativo: 1969-12-31 23:59:59.
        let n = tm_from_epoch(-1).unwrap();
        assert_eq!(
            (n.year, n.mon, n.mday, n.hour, n.min, n.sec),
            (69, 11, 31, 23, 59, 59)
        );
        // 2026-11-10 00:00:00 UTC.
        let r = tm_from_epoch(days_from_civil(2026, 11, 10) * 86_400).unwrap();
        assert_eq!(
            (r.year + 1900, r.mon + 1, r.mday, r.hour),
            (2026, 11, 10, 0)
        );
    }

    #[test]
    fn strftime_subset_c_locale() {
        let tm = tm_from_epoch(951_868_800 + 13 * 3600 + 5 * 60 + 9).unwrap();
        let out = format_tm(b"%Y-%m-%d %H:%M:%S %a %b %j %I%p %%", &tm, 0, b"UTC").unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "2000-03-01 13:05:09 Wed Mar 061 01PM %"
        );
        assert_eq!(
            String::from_utf8(format_tm(b"%z %Z", &tm, -3 * 3600, b"BRT").unwrap()).unwrap(),
            "-0300 BRT"
        );
        assert!(
            format_tm(b"%c", &tm, 0, b"UTC").is_err(),
            "fora do subconjunto: erro, não texto inventado"
        );
    }

    #[test]
    fn ascii_wide_conversions_are_locale_c() {
        assert_eq!(wc_to_ascii(0x41), Some(b'A'));
        assert_eq!(wc_to_ascii(0xe9), None);
    }

    fn rt() -> Runtime {
        super::super::p0_242_255_tests::mock_runtime(Abi::X86_64).expect("mock runtime")
    }

    fn call(rt: &mut Runtime, name: &str, args: &[u64]) -> Return {
        rt.libc_more(name, args)
            .expect("libc_more ok")
            .expect("símbolo do módulo")
    }

    fn cstr(rt: &mut Runtime, s: &[u8]) -> u64 {
        let mut b = s.to_vec();
        b.push(0);
        rt.alloc_bytes(&b).expect("alloc")
    }

    #[test]
    fn mbtowc_ascii_and_eilseq() {
        let mut rt = rt();
        let s = cstr(&mut rt, b"A\xe9");
        let pwc = rt.allocate(4).unwrap();
        assert_eq!(call(&mut rt, "mbtowc", &[pwc, s, 4]).bits as i64, 1);
        assert_eq!(rt.read(pwc, 4).unwrap(), 65u32.to_le_bytes().to_vec());
        assert_eq!(call(&mut rt, "mbtowc", &[pwc, s + 1, 4]).bits as i64, -1);
    }

    #[test]
    fn strtol_sets_endptr_and_range() {
        let mut rt = rt();
        let s = cstr(&mut rt, b"  123abc");
        let end = rt.allocate(8).unwrap();
        let r = call(&mut rt, "strtol", &[s, end, 10]);
        assert_eq!(r.bits as i64, 123);
        assert_eq!(rt.read_word(end).unwrap(), s + 5);
        // Sem conversão: *endptr = nptr.
        let n = cstr(&mut rt, b"xyz");
        call(&mut rt, "strtol", &[n, end, 10]);
        assert_eq!(rt.read_word(end).unwrap(), n);
        // Base inválida: EINVAL, valor 0.
        assert_eq!(call(&mut rt, "strtol", &[s, 0, 1]).bits, 0);
    }

    #[test]
    fn gmtime_then_strftime_round_trip() {
        let mut rt = rt();
        let t = rt.alloc_bytes(&951_868_800i64.to_le_bytes()).unwrap();
        let tm = rt.allocate(64).unwrap();
        let r = call(&mut rt, "gmtime_r", &[t, tm]);
        assert_eq!(r.bits, tm);
        let fields = rt.read_tm(tm).unwrap();
        assert_eq!(
            (
                fields.year,
                fields.mon,
                fields.mday,
                fields.wday,
                fields.yday
            ),
            (100, 2, 1, 3, 60)
        );
        let fmt = cstr(&mut rt, b"%Y-%m-%d %Z");
        let out = rt.allocate(64).unwrap();
        let n = call(&mut rt, "strftime", &[out, 64, fmt, tm]).bits;
        assert_eq!(n, 14);
        assert_eq!(rt.c_string(out).unwrap(), b"2000-03-01 UTC".to_vec());
        // Buffer pequeno: 0 (C), sem escrever.
        assert_eq!(call(&mut rt, "strftime", &[out, 4, fmt, tm]).bits, 0);
    }

    #[test]
    fn semaphores_follow_posix_counts() {
        let mut rt = rt();
        let sem = rt.allocate(32).unwrap();
        assert_eq!(call(&mut rt, "sem_init", &[sem, 0, 1]).bits, 0);
        assert_eq!(call(&mut rt, "sem_wait", &[sem]).bits, 0);
        assert_eq!(call(&mut rt, "sem_trywait", &[sem]).bits as i64, -1);
        assert_eq!(call(&mut rt, "sem_timedwait", &[sem, 0]).bits as i64, -1);
        call(&mut rt, "sem_post", &[sem]);
        let out = rt.allocate(4).unwrap();
        call(&mut rt, "sem_getvalue", &[sem, out]);
        assert_eq!(rt.read(out, 4).unwrap(), 1i32.to_le_bytes().to_vec());
        // sem_wait que bloquearia: erro fatal, não espera.
        call(&mut rt, "sem_wait", &[sem]);
        assert!(rt.libc_more("sem_wait", &[sem, 0]).is_err());
        assert_eq!(call(&mut rt, "sem_destroy", &[sem]).bits, 0);
        assert_eq!(
            call(&mut rt, "sem_post", &[sem]).bits as i64,
            -1,
            "destruído: EINVAL"
        );
    }

    #[test]
    fn inet_pton_v4_and_getcwd() {
        let mut rt = rt();
        let src = cstr(&mut rt, b"10.1.2.3");
        let dst = rt.allocate(16).unwrap();
        assert_eq!(call(&mut rt, "inet_pton", &[2, src, dst]).bits, 1);
        assert_eq!(rt.read(dst, 4).unwrap(), vec![10, 1, 2, 3]);
        let bad = cstr(&mut rt, b"10.1.2");
        assert_eq!(call(&mut rt, "inet_pton", &[2, bad, dst]).bits, 0);
        let buf = rt.allocate(8).unwrap();
        assert_eq!(call(&mut rt, "getcwd", &[buf, 8]).bits, buf);
        assert_eq!(rt.c_string(buf).unwrap(), b"/".to_vec());
    }

    #[test]
    fn sigset_bits_and_membership() {
        let mut rt = rt();
        let set = rt.allocate(8).unwrap();
        call(&mut rt, "sigemptyset", &[set]);
        call(&mut rt, "sigaddset", &[set, 2]);
        assert_eq!(call(&mut rt, "sigismember", &[set, 2]).bits, 1);
        assert_eq!(call(&mut rt, "sigismember", &[set, 3]).bits, 0);
        call(&mut rt, "sigdelset", &[set, 2]);
        assert_eq!(call(&mut rt, "sigismember", &[set, 2]).bits, 0);
        assert_eq!(call(&mut rt, "sigaddset", &[set, 99]).bits as i64, -1);
        call(&mut rt, "sigfillset", &[set]);
        assert_eq!(call(&mut rt, "sigismember", &[set, 64]).bits, 1);
    }

    #[test]
    fn string_helpers_c_semantics() {
        let mut rt = rt();
        let buf = rt.allocate(16).unwrap();
        let hello = cstr(&mut rt, b"abc");
        rt.write(buf, b"ab\0").unwrap();
        call(&mut rt, "strcat", &[buf, hello]);
        assert_eq!(rt.c_string(buf).unwrap(), b"ababc".to_vec());
        let x = cstr(&mut rt, b"HeLLo");
        let y = cstr(&mut rt, b"hello");
        assert_eq!(call(&mut rt, "strcasecmp", &[x, y]).bits, 0);
        let short = cstr(&mut rt, b"hEl");
        assert_eq!(call(&mut rt, "strncasecmp", &[x, short, 3]).bits, 0);
        assert_eq!(call(&mut rt, "strnlen", &[x, 3]).bits, 3);
        let dst = rt.allocate(4).unwrap();
        assert_eq!(call(&mut rt, "strlcpy", &[dst, x, 4]).bits, 5);
        assert_eq!(rt.c_string(dst).unwrap(), b"HeL".to_vec());
    }

    #[test]
    fn arm32_time_shims_respect_32bit_time_t_and_timespec() {
        let mut rt =
            super::super::p0_242_255_tests::mock_runtime(Abi::Arm).expect("arm mock runtime");

        // time(time_t *): writes 4 bytes and leaves trailing canary intact.
        let tbuf = rt
            .alloc_bytes(&[0u8, 0, 0, 0, 0xDE, 0xAD, 0xBE, 0xEF])
            .unwrap();
        let ret = call(&mut rt, "time", &[tbuf]).bits as i32;
        assert!(ret > 1_700_000_000);
        assert_eq!(rt.read(tbuf, 4).unwrap(), ret.to_le_bytes());
        assert_eq!(
            rt.read(tbuf + 4, 4).unwrap(),
            vec![0xDE, 0xAD, 0xBE, 0xEF],
            "LP32 time() must not overwrite past 4 bytes"
        );

        // clock_gettime: writes 8-byte timespec and leaves trailing canary intact.
        let mut ts_init = [0u8; 16];
        ts_init[8..16].copy_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD, 0x11, 0x22, 0x33, 0x44]);
        let ts = rt.alloc_bytes(&ts_init).unwrap();
        assert_eq!(call(&mut rt, "clock_gettime", &[0, ts]).bits, 0);
        let tv_sec = i32::from_le_bytes(rt.read(ts, 4).unwrap().try_into().unwrap());
        let tv_nsec = i32::from_le_bytes(rt.read(ts + 4, 4).unwrap().try_into().unwrap());
        assert!(tv_sec > 1_700_000_000);
        assert!((0..1_000_000_000).contains(&tv_nsec));
        assert_eq!(
            rt.read(ts + 8, 8).unwrap(),
            vec![0xAA, 0xBB, 0xCC, 0xDD, 0x11, 0x22, 0x33, 0x44],
            "LP32 clock_gettime() must not overflow 8-byte timespec"
        );

        // gmtime_r: reads only 4 bytes, ignoring garbage in bytes 4..8.
        let mut t_in = [0u8; 8];
        t_in[0..4].copy_from_slice(&951_868_800i32.to_le_bytes());
        t_in[4..8].copy_from_slice(&[0x7F, 0x7F, 0x7F, 0x7F]);
        let t_ptr = rt.alloc_bytes(&t_in).unwrap();
        let tm = rt.allocate(64).unwrap();
        assert_eq!(call(&mut rt, "gmtime_r", &[t_ptr, tm]).bits, tm);
        let fields = rt.read_tm(tm).unwrap();
        assert_eq!(
            (fields.year + 1900, fields.mon + 1, fields.mday),
            (2000, 3, 1)
        );
    }

    #[test]
    fn fortified_chk_and_bounded_string_guards() {
        let mut rt = rt();
        let dst = rt.allocate(32).unwrap();
        let empty = cstr(&mut rt, b"");

        // __strncpy_chk with giant n == dstlen must reject cleanly (no host OOM).
        let huge = 64u64 * 1024 * 1024 * 1024;
        let err = rt
            .libc_more("__strncpy_chk", &[dst, empty, huge, huge])
            .expect_err("oversized __strncpy_chk must fail");
        assert_eq!(err.code, "NATIVE_MEMORY");

        // __strncpy_chk2 enforces srclen.
        let src = cstr(&mut rt, b"hello");
        let err = rt
            .libc_more("__strncpy_chk2", &[dst, src, 5, 32, 3])
            .expect_err("__strncpy_chk2 must reject read > srclen");
        assert_eq!(err.code, "NATIVE_ABORT");
        assert_eq!(
            call(&mut rt, "__strncpy_chk2", &[dst, src, 3, 32, 3]).bits,
            dst
        );
        assert_eq!(rt.read(dst, 3).unwrap(), b"hel");

        // __strcat_chk enforces dstlen.
        rt.write(dst, b"abc\0").unwrap();
        let err = rt
            .libc_more("__strcat_chk", &[dst, src, 8])
            .expect_err("__strcat_chk must reject overflow past dstlen");
        assert_eq!(err.code, "NATIVE_ABORT");
        assert_eq!(call(&mut rt, "__strcat_chk", &[dst, src, 9]).bits, dst);
        assert_eq!(rt.c_string(dst).unwrap(), b"abchello");

        // __FD_SET_chk handles huge setsize without multiplication overflow.
        let set = rt.allocate(8).unwrap();
        rt.write(set, &[0u8; 8]).unwrap();
        assert_eq!(
            call(&mut rt, "__FD_SET_chk", &[3, set, u64::MAX / 4]).bits,
            0
        );
        assert_eq!(call(&mut rt, "__FD_ISSET_chk", &[3, set, 8]).bits, 1);
        let err = rt
            .libc_more("__FD_SET_chk", &[64, set, 8])
            .expect_err("fd == setsize*8 must abort");
        assert_eq!(err.code, "NATIVE_ABORT");

        // getentropy fills requested bytes via OS CSPRNG.
        let ent = rt.allocate(32).unwrap();
        assert_eq!(call(&mut rt, "getentropy", &[ent, 32]).bits, 0);
        let err_ret = call(&mut rt, "getentropy", &[ent, 257]);
        assert_eq!(err_ret.bits as i64, -1);
    }

    #[test]
    fn strncasecmp_and_strncat_stop_at_n_before_unmapped_page() {
        let mut rt = rt();
        // Map a single page at 0x3000_0000; 0x3000_1000 is unmapped.
        rt.map(0x3000_0000, 0x1000).unwrap();
        let edge = 0x3000_0ffd;
        rt.write(edge, b"AbC").unwrap(); // no NUL before unmapped page
        let other = cstr(&mut rt, b"abcXYZ");
        assert_eq!(call(&mut rt, "strncasecmp", &[edge, other, 3]).bits, 0);

        let dst = rt.allocate(16).unwrap();
        rt.write(dst, b"hi:\0").unwrap();
        assert_eq!(call(&mut rt, "strncat", &[dst, edge, 3]).bits, dst);
        assert_eq!(rt.c_string(dst).unwrap(), b"hi:AbC");
    }

    #[test]
    fn arm32_pthread_attr_and_sigset_respect_lp32_sizes() {
        let mut rt =
            super::super::p0_242_255_tests::mock_runtime(Abi::Arm).expect("arm mock runtime");

        // pthread_attr_t is 40 bytes on ARM32; trailing canary at +40 must survive.
        let mut attr_buf = [0x5Au8; 64];
        attr_buf[40..44].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
        let attr = rt.alloc_bytes(&attr_buf).unwrap();
        assert_eq!(call(&mut rt, "pthread_attr_init", &[attr]).bits, 0);
        assert_eq!(rt.read(attr, 40).unwrap(), vec![0u8; 40]);
        assert_eq!(
            rt.read(attr + 40, 4).unwrap(),
            vec![0xDE, 0xAD, 0xBE, 0xEF],
            "LP32 pthread_attr_init must not overwrite past 40 bytes"
        );

        // sigset_t is 4 bytes on ARM32; trailing canary at +4 must survive.
        let sigset = rt
            .alloc_bytes(&[0u8, 0, 0, 0, 0xCA, 0xFE, 0xBA, 0xBE])
            .unwrap();
        assert_eq!(call(&mut rt, "sigfillset", &[sigset]).bits, 0);
        assert_eq!(rt.read(sigset, 4).unwrap(), u32::MAX.to_le_bytes());
        assert_eq!(
            rt.read(sigset + 4, 4).unwrap(),
            vec![0xCA, 0xFE, 0xBA, 0xBE],
            "LP32 sigfillset must not overwrite past 4 bytes"
        );
        assert_eq!(call(&mut rt, "sigemptyset", &[sigset]).bits, 0);
        assert_eq!(call(&mut rt, "sigaddset", &[sigset, 15]).bits, 0);
        assert_eq!(call(&mut rt, "sigismember", &[sigset, 15]).bits, 1);
        assert_eq!(
            call(&mut rt, "sigaddset", &[sigset, 33]).bits as i64,
            -1,
            "signal 33 is out of range for 32-bit sigset_t"
        );
        assert_eq!(
            rt.read(sigset + 4, 4).unwrap(),
            vec![0xCA, 0xFE, 0xBA, 0xBE],
            "LP32 sigaddset must not overwrite past 4 bytes"
        );

        // struct sigaction is 16 bytes on ARM32; trailing canary at +16 must survive.
        let mut sa_buf = [0x33u8; 32];
        sa_buf[16..20].copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);
        let sa = rt.alloc_bytes(&sa_buf).unwrap();
        assert_eq!(call(&mut rt, "sigaction", &[15, 0, sa]).bits, 0);
        assert_eq!(rt.read(sa, 16).unwrap(), vec![0u8; 16]);
        assert_eq!(rt.read(sa + 16, 4).unwrap(), vec![0x11, 0x22, 0x33, 0x44]);
    }

    #[test]
    fn strtoul_handles_high_bit_u64_and_arm32_lp32_and_softfp_doubles() {
        // 64-bit ABIs: values in [2^63, 2^64-1] must parse cleanly without ERANGE.
        for abi in [Abi::X86_64, Abi::Arm64] {
            let mut rt =
                super::super::p0_242_255_tests::mock_runtime(abi).expect("64-bit mock runtime");
            let s = cstr(&mut rt, b"0x8000000000000000");
            assert_eq!(call(&mut rt, "strtoull", &[s, 0, 16]).bits, 1u64 << 63);
            assert_eq!(rt.errno, 0, "valid high-bit u64 must not set ERANGE");
            let s2 = cstr(&mut rt, b"18446744073709551615");
            assert_eq!(call(&mut rt, "strtoul", &[s2, 0, 10]).bits, u64::MAX);
            assert_eq!(rt.errno, 0, "u64::MAX must not set ERANGE");
            // Overflowing u64 saturates to u64::MAX and sets ERANGE.
            let s3 = cstr(&mut rt, b"18446744073709551616");
            assert_eq!(call(&mut rt, "strtoull", &[s3, 0, 10]).bits, u64::MAX);
            assert_ne!(rt.errno, 0);
            let err = u32::from_le_bytes(rt.read(rt.errno, 4).unwrap().try_into().unwrap());
            assert_eq!(err, ERANGE);

            let fp = cstr(&mut rt, b"3.5");
            let r_atof = call(&mut rt, "atof", &[fp]);
            assert_eq!(r_atof.fp_bits, Some(3.5f64.to_bits()));
            let r_strtod = call(&mut rt, "strtod", &[fp, 0]);
            assert_eq!(r_strtod.fp_bits, Some(3.5f64.to_bits()));
        }

        // ARM32 (LP32 + softfp): atof/strtod return double bits in r0:r1 (`bits`, fp_bits=None),
        // strtol/strtoul clamp to 32-bit long, while strtoll/strtoull stay 64-bit.
        let mut rt =
            super::super::p0_242_255_tests::mock_runtime(Abi::Arm).expect("arm mock runtime");
        let fp = cstr(&mut rt, b"3.5");
        let r_atof = call(&mut rt, "atof", &[fp]);
        assert_eq!(r_atof.bits, 3.5f64.to_bits());
        assert_eq!(r_atof.fp_bits, None);
        let r_strtod = call(&mut rt, "strtod", &[fp, 0]);
        assert_eq!(r_strtod.bits, 3.5f64.to_bits());
        assert_eq!(r_strtod.fp_bits, None);

        let big32 = cstr(&mut rt, b"5000000000");
        assert_eq!(
            call(&mut rt, "strtol", &[big32, 0, 10]).bits as i64,
            i64::from(i32::MAX)
        );
        assert_eq!(
            call(&mut rt, "strtoul", &[big32, 0, 10]).bits,
            u64::from(u32::MAX)
        );
        assert_eq!(
            call(&mut rt, "strtoull", &[big32, 0, 10]).bits,
            5_000_000_000
        );
        let neg1 = cstr(&mut rt, b"-1");
        assert_eq!(
            call(&mut rt, "strtoul", &[neg1, 0, 10]).bits,
            u64::from(u32::MAX)
        );
        assert_eq!(call(&mut rt, "strtoull", &[neg1, 0, 10]).bits, u64::MAX);
    }

    #[test]
    fn arm32_gettimeofday_respects_lp32_timeval_and_strrchr_chk_aborts_on_overflow() {
        let mut rt =
            super::super::p0_242_255_tests::mock_runtime(Abi::Arm).expect("arm mock runtime");

        // struct timeval is 8 bytes on ARM32; trailing canary at +8 must survive.
        let mut tv_buf = [0u8; 16];
        tv_buf[8..12].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
        let tv = rt.alloc_bytes(&tv_buf).unwrap();
        assert_eq!(call(&mut rt, "gettimeofday", &[tv, 0]).bits, 0);
        let raw = rt.read(tv, 12).unwrap();
        let tv_sec = i32::from_le_bytes(raw[0..4].try_into().unwrap());
        let tv_usec = i32::from_le_bytes(raw[4..8].try_into().unwrap());
        assert!(tv_sec > 0, "tv_sec must be populated");
        assert!(
            (0..1_000_000).contains(&tv_usec),
            "tv_usec out of range: {tv_usec}"
        );
        assert_eq!(
            &raw[8..12],
            &[0xDE, 0xAD, 0xBE, 0xEF],
            "LP32 gettimeofday must not overwrite past 8 bytes"
        );

        let s = cstr(&mut rt, b"abc");
        let hit = call(&mut rt, "__strrchr_chk", &[s, b'b' as u64, 4]).bits;
        assert_eq!(hit, s + 1);
        assert!(matches!(
            rt.libc_more("__strrchr_chk", &[s, b'b' as u64, 3]),
            Err(ref e) if e.code == "NATIVE_ABORT"
        ));
    }
}
