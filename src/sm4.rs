//! SM4（GB/T 32907-2016）分组密码，以及配套的 base64 / hex 编解码。
//!
//! 为什么自己写而不加依赖：这里只需要「拿一段密文按给定 key/iv 解回明文」，
//! 用到的算法面很小（ECB / CBC + 两种填充），手写两百行就能覆盖，而且和
//! `api.rs` 里那份自制 base64 一致 —— 这个项目刻意不引入密码学 crate，
//! 免得给一个「打开文本文件」的工具塞进一棵很深的依赖树。
//!
//! 只有标准的 SM4-CBC，没有 GCM/CTR，也没有硬件指令加速：解密一段几十 KB
//! 的接口响应在毫秒级，够用。

/// 轮函数用的 S 盒。
const SBOX: [u8; 256] = [
    0xd6, 0x90, 0xe9, 0xfe, 0xcc, 0xe1, 0x3d, 0xb7, 0x16, 0xb6, 0x14, 0xc2, 0x28, 0xfb, 0x2c, 0x05,
    0x2b, 0x67, 0x9a, 0x76, 0x2a, 0xbe, 0x04, 0xc3, 0xaa, 0x44, 0x13, 0x26, 0x49, 0x86, 0x06, 0x99,
    0x9c, 0x42, 0x50, 0xf4, 0x91, 0xef, 0x98, 0x7a, 0x33, 0x54, 0x0b, 0x43, 0xed, 0xcf, 0xac, 0x62,
    0xe4, 0xb3, 0x1c, 0xa9, 0xc9, 0x08, 0xe8, 0x95, 0x80, 0xdf, 0x94, 0xfa, 0x75, 0x8f, 0x3f, 0xa6,
    0x47, 0x07, 0xa7, 0xfc, 0xf3, 0x73, 0x17, 0xba, 0x83, 0x59, 0x3c, 0x19, 0xe6, 0x85, 0x4f, 0xa8,
    0x68, 0x6b, 0x81, 0xb2, 0x71, 0x64, 0xda, 0x8b, 0xf8, 0xeb, 0x0f, 0x4b, 0x70, 0x56, 0x9d, 0x35,
    0x1e, 0x24, 0x0e, 0x5e, 0x63, 0x58, 0xd1, 0xa2, 0x25, 0x22, 0x7c, 0x3b, 0x01, 0x21, 0x78, 0x87,
    0xd4, 0x00, 0x46, 0x57, 0x9f, 0xd3, 0x27, 0x52, 0x4c, 0x36, 0x02, 0xe7, 0xa0, 0xc4, 0xc8, 0x9e,
    0xea, 0xbf, 0x8a, 0xd2, 0x40, 0xc7, 0x38, 0xb5, 0xa3, 0xf7, 0xf2, 0xce, 0xf9, 0x61, 0x15, 0xa1,
    0xe0, 0xae, 0x5d, 0xa4, 0x9b, 0x34, 0x1a, 0x55, 0xad, 0x93, 0x32, 0x30, 0xf5, 0x8c, 0xb1, 0xe3,
    0x1d, 0xf6, 0xe2, 0x2e, 0x82, 0x66, 0xca, 0x60, 0xc0, 0x29, 0x23, 0xab, 0x0d, 0x53, 0x4e, 0x6f,
    0xd5, 0xdb, 0x37, 0x45, 0xde, 0xfd, 0x8e, 0x2f, 0x03, 0xff, 0x6a, 0x72, 0x6d, 0x6c, 0x5b, 0x51,
    0x8d, 0x1b, 0xaf, 0x92, 0xbb, 0xdd, 0xbc, 0x7f, 0x11, 0xd9, 0x5c, 0x41, 0x1f, 0x10, 0x5a, 0xd8,
    0x0a, 0xc1, 0x31, 0x88, 0xa5, 0xcd, 0x7b, 0xbd, 0x2d, 0x74, 0xd0, 0x12, 0xb8, 0xe5, 0xb4, 0xb0,
    0x89, 0x69, 0x97, 0x4a, 0x0c, 0x96, 0x77, 0x7e, 0x65, 0xb9, 0xf1, 0x09, 0xc5, 0x6e, 0xc6, 0x84,
    0x18, 0xf0, 0x7d, 0xec, 0x3a, 0xdc, 0x4d, 0x20, 0x79, 0xee, 0x5f, 0x3e, 0xd7, 0xcb, 0x39, 0x48,
];

const FK: [u32; 4] = [0xa3b1_bac6, 0x56aa_3350, 0x677d_9197, 0xb270_22dc];

const CK: [u32; 32] = [
    0x0007_0e15, 0x1c23_2a31, 0x383f_464d, 0x545b_6269, 0x7077_7e85, 0x8c93_9aa1, 0xa8af_b6bd,
    0xc4cb_d2d9, 0xe0e7_eef5, 0xfc03_0a11, 0x181f_262d, 0x343b_4249, 0x5057_5e65, 0x6c73_7a81,
    0x888f_969d, 0xa4ab_b2b9, 0xc0c7_ced5, 0xdce3_eaf1, 0xf8ff_060d, 0x141b_2229, 0x3037_3e45,
    0x4c53_5a61, 0x686f_767d, 0x848b_9299, 0xa0a7_aeb5, 0xbcc3_cad1, 0xd8df_e6ed, 0xf4fb_0209,
    0x1017_1e25, 0x2c33_3a41, 0x484f_565d, 0x646b_7279,
];

/// 加密模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Cbc,
    Ecb,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Cbc => "CBC",
            Mode::Ecb => "ECB",
        }
    }
}

/// 去填充方式。国密后端最常见 PKCS#7；老系统常用补 0；也有刚好对齐不补的。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Padding {
    #[default]
    Pkcs7,
    Zero,
    None,
}

impl Padding {
    pub fn label(self) -> &'static str {
        match self {
            Padding::Pkcs7 => "PKCS#7",
            Padding::Zero => "补 0",
            Padding::None => "无",
        }
    }
}

/// 一次解密需要的全部参数。
#[derive(Debug, Clone)]
pub struct Config {
    pub key: [u8; 16],
    pub iv: [u8; 16],
    pub mode: Mode,
    pub padding: Padding,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            key: [0; 16],
            iv: [0; 16],
            mode: Mode::Cbc,
            padding: Padding::Pkcs7,
        }
    }
}

#[inline]
fn tau(a: u32) -> u32 {
    let b = a.to_be_bytes();
    u32::from_be_bytes([
        SBOX[b[0] as usize],
        SBOX[b[1] as usize],
        SBOX[b[2] as usize],
        SBOX[b[3] as usize],
    ])
}

/// 线性变换 L。
#[inline]
fn l(b: u32) -> u32 {
    b ^ b.rotate_left(2) ^ b.rotate_left(10) ^ b.rotate_left(18) ^ b.rotate_left(24)
}

/// 密钥扩展用的 L'。
#[inline]
fn l_key(b: u32) -> u32 {
    b ^ b.rotate_left(13) ^ b.rotate_left(23)
}

#[inline]
fn round(x0: u32, x1: u32, x2: u32, x3: u32, rk: u32) -> u32 {
    x0 ^ l(tau(x1 ^ x2 ^ x3 ^ rk))
}

/// 32 个轮密钥。
fn schedule(key: &[u8; 16]) -> [u32; 32] {
    let mut k = [0u32; 4];
    for i in 0..4 {
        let mut word = [0u8; 4];
        word.copy_from_slice(&key[i * 4..i * 4 + 4]);
        k[i] = u32::from_be_bytes(word) ^ FK[i];
    }
    let mut rk = [0u32; 32];
    for i in 0..32 {
        let next = k[0] ^ l_key(tau(k[1] ^ k[2] ^ k[3] ^ CK[i]));
        rk[i] = next;
        k[0] = k[1];
        k[1] = k[2];
        k[2] = k[3];
        k[3] = next;
    }
    rk
}

/// 一块 16 字节的加/解密：`rk` 顺序决定方向（加密正序，解密逆序）。
fn block(rk: &[u32; 32], input: &[u8], output: &mut [u8]) {
    let mut x = [0u32; 4];
    for i in 0..4 {
        let mut word = [0u8; 4];
        word.copy_from_slice(&input[i * 4..i * 4 + 4]);
        x[i] = u32::from_be_bytes(word);
    }
    for rk in rk.iter() {
        let next = round(x[0], x[1], x[2], x[3], *rk);
        x[0] = x[1];
        x[1] = x[2];
        x[2] = x[3];
        x[3] = next;
    }
    // 反序变换 R。
    for i in 0..4 {
        output[i * 4..i * 4 + 4].copy_from_slice(&x[3 - i].to_be_bytes());
    }
}

/// 把一组输入按 16 字节分组处理后拼起来；CBC 会串上 IV。
fn run(config: &Config, input: &[u8], decrypt: bool) -> Vec<u8> {
    let mut rk = schedule(&config.key);
    if decrypt {
        rk.reverse();
    }
    let blocks = input.len() / 16;
    let mut out = vec![0u8; blocks * 16];
    let mut chain = config.iv;
    for index in 0..blocks {
        let src = &input[index * 16..index * 16 + 16];
        let mut scratch = [0u8; 16];
        match config.mode {
            Mode::Ecb => {
                let mut dst = [0u8; 16];
                block(&rk, src, &mut dst);
                out[index * 16..index * 16 + 16].copy_from_slice(&dst);
            }
            Mode::Cbc => {
                if decrypt {
                    // 先解密，再和上一块密文（或 IV）异或。
                    block(&rk, src, &mut scratch);
                    for i in 0..16 {
                        out[index * 16 + i] = scratch[i] ^ chain[i];
                    }
                    chain.copy_from_slice(src);
                } else {
                    for i in 0..16 {
                        scratch[i] = src[i] ^ chain[i];
                    }
                    let mut dst = [0u8; 16];
                    block(&rk, &scratch, &mut dst);
                    out[index * 16..index * 16 + 16].copy_from_slice(&dst);
                    chain = dst;
                }
            }
        }
    }
    out
}

/// 解密并去填充。输入长度不是 16 的倍数时直接报错（说明 key/编码选错了）。
pub fn decrypt(cipher: &[u8], config: &Config) -> Result<Vec<u8>, String> {
    if cipher.is_empty() {
        return Err("密文为空".to_string());
    }
    if cipher.len() % 16 != 0 {
        return Err(format!(
            "密文 {} 字节，不是 16 的倍数 —— base64/hex 选错了或数据被截断",
            cipher.len()
        ));
    }
    let mut plain = run(config, cipher, true);
    match config.padding {
        Padding::Pkcs7 => {
            let pad = *plain.last().unwrap_or(&0) as usize;
            if pad == 0 || pad > 16 || pad > plain.len() {
                return Err(format!(
                    "PKCS#7 填充字节是 {pad}，不合法 —— key/iv 不对，或换成「补 0 / 无」试试"
                ));
            }
            if !plain[plain.len() - pad..].iter().all(|b| *b as usize == pad) {
                return Err(
                    "PKCS#7 填充内容不一致 —— key/iv 不对，或换成「补 0 / 无」试试".to_string(),
                );
            }
            plain.truncate(plain.len() - pad);
        }
        Padding::Zero => {
            while plain.last() == Some(&0) {
                plain.pop();
            }
        }
        Padding::None => {}
    }
    Ok(plain)
}

/// 加密（补齐）。只有测试用得到：面板需要它做「加密 → 解回来」的自检，
/// 生产路径永远是解密。
#[cfg(test)]
pub fn encrypt(plain: &[u8], config: &Config) -> Vec<u8> {
    let mut buffer = plain.to_vec();
    match config.padding {
        Padding::Pkcs7 => {
            let pad = 16 - (buffer.len() % 16);
            buffer.extend(std::iter::repeat(pad as u8).take(pad));
        }
        Padding::Zero => {
            let pad = (16 - (buffer.len() % 16)) % 16;
            buffer.extend(std::iter::repeat(0u8).take(pad));
        }
        Padding::None => {
            let pad = (16 - (buffer.len() % 16)) % 16;
            buffer.extend(std::iter::repeat(0u8).take(pad));
        }
    }
    run(config, &buffer, false)
}

// ------------------------------------------------------------------ 编解码

/// 严格些的 base64 解码：容忍空白、换行、URL-safe 的 `-_`，也容忍缺省 `=`。
pub fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    let mut clean = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '+' | '/' => clean.push(ch),
            '-' => clean.push('+'),
            '_' => clean.push('/'),
            '=' => {}
            c if c.is_whitespace() => {}
            c => return Err(format!("base64 里出现了非法字符 {c:?}")),
        }
    }
    if clean.len() % 4 == 1 {
        return Err("base64 长度不合法".to_string());
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    let bytes = clean.as_bytes();
    for chunk in bytes.chunks(4) {
        let mut value = 0u32;
        for (index, byte) in chunk.iter().enumerate() {
            let digit = match byte {
                b'A'..=b'Z' => byte - b'A',
                b'a'..=b'z' => byte - b'a' + 26,
                b'0'..=b'9' => byte - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return Err("base64 解码失败".to_string()),
            } as u32;
            value |= digit << (18 - 6 * index);
        }
        out.push((value >> 16) as u8);
        if chunk.len() > 2 {
            out.push((value >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(value as u8);
        }
    }
    Ok(out)
}

/// 十六进制解码：`A1 B2`、`a1b2`、`a1:b2` 都认。
pub fn hex_decode(text: &str) -> Result<Vec<u8>, String> {
    let digits: Vec<u8> = text
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b':' && *b != b'-' && *b != b',')
        .collect();
    if digits.len() % 2 != 0 {
        return Err(format!("hex 位数是 {}，不是偶数", digits.len()));
    }
    let mut out = Vec::with_capacity(digits.len() / 2);
    for pair in digits.chunks(2) {
        let hi = hex_val(pair[0])?;
        let lo = hex_val(pair[1])?;
        out.push(hi << 4 | lo);
    }
    Ok(out)
}

fn hex_val(byte: u8) -> Result<u8, String> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(format!("hex 里出现了非法字符 {:?}", byte as char)),
    }
}

/// key/iv 的文本形式：32 位 hex 优先，其次 24 字符 base64，最后按原始字节。
///
/// 三种都试，因为国密接口的 key 在文档里三种写法都见过；长度不对时给出
/// 明确的「现在几个字节」而不是一句「参数错误」。
pub fn parse_fixed(text: &str, what: &str) -> Result<[u8; 16], String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(format!("{what} 为空"));
    }
    let compact: String = trimmed
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ':' && *c != '-')
        .collect();

    // 32 位 hex
    if compact.len() == 32 && compact.chars().all(|c| c.is_ascii_hexdigit()) {
        if let Ok(bytes) = hex_decode(&compact) {
            if bytes.len() == 16 {
                let mut out = [0u8; 16];
                out.copy_from_slice(&bytes);
                return Ok(out);
            }
        }
    }
    // 24 字符 base64
    if compact.len() == 24 {
        if let Ok(bytes) = base64_decode(&compact) {
            if bytes.len() == 16 {
                let mut out = [0u8; 16];
                out.copy_from_slice(&bytes);
                return Ok(out);
            }
        }
    }
    // 原始 16 字节
    let raw = trimmed.as_bytes();
    if raw.len() == 16 {
        let mut out = [0u8; 16];
        out.copy_from_slice(raw);
        return Ok(out);
    }
    Err(format!(
        "{what} 解出来是 {} 字节，需要 16 字节：32 位 hex / 24 字符 base64 / 16 个 ASCII 字符",
        raw.len()
    ))
}

/// 把任意二进制结果渲染成可读文本：能当 UTF-8 就直接用，否则退回 hex。
pub fn render(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) if !text.chars().any(|c| c.is_control() && c != '\n' && c != '\r' && c != '\t') => {
            text.to_string()
        }
        _ => {
            let mut out = String::with_capacity(bytes.len() * 2);
            for byte in bytes {
                out.push_str(&format!("{byte:02x}"));
            }
            out
        }
    }
}

/// JSON 响应里挑出真正被加密的那一段。
///
/// 接口的密文位置五花八门：`data`（字符串）、`data.cipher`、`result`……这里
/// 按优先级找第一个「看着像密文」的字符串字段 —— 长度足够、能 base64 解出
/// 16 的倍数。找不到就返回整个响应体，让人自己改。
pub fn extract_cipher(body: &str) -> Option<String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body.trim()) else {
        return None;
    };
    const KEYS: [&str; 6] = ["data", "cipher", "ciphertext", "content", "result", "encrypt"];
    // 两轮：先只认「解码后正好是 16 的倍数」的字段（真密文都长这样），
    // 一个都没有再退回任意足够长的 base64 —— 有些接口把密文和别的字段拼在一起。
    for strict in [true, false] {
        if let Some(found) = walk(&value, &KEYS, 0, strict) {
            return Some(found);
        }
    }
    None
}

fn walk(
    value: &serde_json::Value,
    keys: &[&str],
    depth: usize,
    strict: bool,
) -> Option<String> {
    if depth > 4 {
        return None;
    }
    match value {
        serde_json::Value::Object(map) => {
            for key in keys {
                if let Some(serde_json::Value::String(text)) = map.get(*key) {
                    if looks_like_cipher(text, strict) {
                        return Some(text.clone());
                    }
                }
            }
            for (_, child) in map {
                if let Some(found) = walk(child, keys, depth + 1, strict) {
                    return Some(found);
                }
            }
            None
        }
        serde_json::Value::Array(items) => {
            for item in items {
                if let Some(found) = walk(item, keys, depth + 1, strict) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

/// 长度 ≥ 16 且 base64 解出来是 16 的倍数，才认为它是密文而不是普通文本。
///
/// `strict` 为假时只要求「能解码且不短于 16 字节」。留着这条宽松路径是因为
/// 有些接口把 IV 或 tag 直接拼在密文前后，长度就不再是 16 的倍数 —— 那种
/// 情况宁可让人看见、自己判断，也不要静默地一个候选都找不到。
fn looks_like_cipher(text: &str, strict: bool) -> bool {
    let trimmed = text.trim();
    if trimmed.len() < 16 {
        return false;
    }
    match base64_decode(trimmed) {
        Ok(bytes) if bytes.len() >= 16 => {
            if strict {
                bytes.len() % 16 == 0
            } else {
                true
            }
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GB/T 32907-2016 附录 A 的标准向量：一次加密。
    #[test]
    fn matches_the_standard_block_vector() {
        let key: [u8; 16] = [
            0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54,
            0x32, 0x10,
        ];
        let rk = schedule(&key);
        let input = key;
        let mut output = [0u8; 16];
        block(&rk, &input, &mut output);
        let expected: [u8; 16] = [
            0x68, 0x1e, 0xdf, 0x34, 0xd2, 0x06, 0x96, 0x5e, 0x86, 0xb3, 0xe9, 0x4f, 0x53, 0x6e,
            0x42, 0x46,
        ];
        assert_eq!(output, expected);
    }

    /// 一百万次迭代后的官方结果，顺带确认轮密钥方向没错。
    #[test]
    fn matches_the_standard_million_round_vector() {
        let mut data: [u8; 16] = [
            0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54,
            0x32, 0x10,
        ];
        let rk = schedule(&data);
        let mut out = [0u8; 16];
        for _ in 0..1_000_000 {
            block(&rk, &data, &mut out);
            data = out;
        }
        let expected: [u8; 16] = [
            0x59, 0x52, 0x98, 0xc7, 0xc6, 0xfd, 0x27, 0x1f, 0x04, 0x02, 0xf8, 0x04, 0xc3, 0x3d,
            0x3f, 0x66,
        ];
        assert_eq!(out, expected);
    }

    #[test]
    fn cbc_round_trip_with_pkcs7() {
        let config = Config {
            key: *b"0123456789abcdef",
            iv: *b"fedcba9876543210",
            mode: Mode::Cbc,
            padding: Padding::Pkcs7,
        };
        for sample in ["hello", "看起来是中文的响应", ""] {
            let cipher = encrypt(sample.as_bytes(), &config);
            assert_eq!(cipher.len() % 16, 0);
            let plain = decrypt(&cipher, &config).expect("should decrypt");
            assert_eq!(std::str::from_utf8(&plain).unwrap(), sample);
        }
    }

    #[test]
    fn ecb_round_trip_with_zero_padding() {
        let config = Config {
            key: *b"0123456789abcdef",
            iv: [0; 16],
            mode: Mode::Ecb,
            padding: Padding::Zero,
        };
        let cipher = encrypt(b"abc", &config);
        let plain = decrypt(&cipher, &config).expect("should decrypt");
        assert_eq!(&plain, b"abc");
    }

    #[test]
    fn key_parses_as_hex_base64_and_ascii() {
        // 32 位 hex → 16 字节原始值
        assert_eq!(
            parse_fixed("0123456789abcdeffedcba9876543210", "key").unwrap(),
            [
                0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xfe, 0xdc, 0xba, 0x98, 0x76,
                0x54, 0x32, 0x10
            ]
        );
        // 16 个 ASCII 字符走原始字节
        assert_eq!(parse_fixed("0123456789abcdef", "key").unwrap(), *b"0123456789abcdef");
        // 24 字符 base64 解出 16 字节
        assert_eq!(
            parse_fixed("MDEyMzQ1Njc4OWFiY2RlZg==", "key").unwrap(),
            *b"0123456789abcdef"
        );
        assert!(parse_fixed("short", "key").is_err());
        assert!(parse_fixed("", "key").is_err());
    }

    #[test]
    fn base64_tolerates_whitespace_and_url_safe() {
        let decoded = base64_decode("MDEyMzQ1\nNjc4OWFi\nY2RlZg==").unwrap();
        assert_eq!(decoded, b"0123456789abcdef");
        assert_eq!(base64_decode("-_8=").unwrap(), vec![0xfb, 0xff]);
        assert!(base64_decode("!!!!").is_err());
    }

    #[test]
    fn hex_accepts_the_usual_separators() {
        assert_eq!(hex_decode("00 11 22").unwrap(), vec![0x00, 0x11, 0x22]);
        assert_eq!(hex_decode("00:11:22").unwrap(), vec![0x00, 0x11, 0x22]);
        assert!(hex_decode("0").is_err());
    }

    /// 面板的自动取密文：认 `data`，也认嵌套，普通中文不算密文。
    #[test]
    fn extracts_the_data_field_from_a_json_response() {
        // 24 字节密文（1.5 块）—— 不严格时也该认出来。
        let body = r#"{"code":200,"msg":"查询成功","data":"GHUL7hn/De9vRdZ/R6nShvgGKGEQpV4+"}"#;
        assert_eq!(
            extract_cipher(body).as_deref(),
            Some("GHUL7hn/De9vRdZ/R6nShvgGKGEQpV4+")
        );

        let nested = r#"{"code":200,"data":{"cipher":"GHUL7hn/De9vRdZ/R6nShvgGKGEQpV4+"}}"#;
        assert_eq!(
            extract_cipher(nested).as_deref(),
            Some("GHUL7hn/De9vRdZ/R6nShvgGKGEQpV4+")
        );

        let plain = r#"{"code":200,"data":"查询成功"}"#;
        assert_eq!(extract_cipher(plain), None);
        assert_eq!(extract_cipher("not json"), None);
    }

    /// 严格模式优先选「解码后是 16 倍数」的字段：同一层里放着一段 24 字节的
    /// 干扰串和一段真正的密文时，不能挑错。
    #[test]
    fn prefers_a_whole_block_over_a_partial_one() {
        let body = concat!(
            r#"{"data":"GHUL7hn/De9vRdZ/R6nShvgGKGEQpV4+","#,
            r#""result":"MDEyMzQ1Njc4OWFiY2RlZg=="}"#
        );
        // data 先出现但不整块；result 是 16 字节 —— 严格轮会挑 result。
        assert_eq!(
            extract_cipher(body).as_deref(),
            Some("MDEyMzQ1Njc4OWFiY2RlZg==")
        );
    }

    #[test]
    fn render_falls_back_to_hex_for_binary() {
        assert_eq!(render("中文".as_bytes()), "中文");
        assert_eq!(render(&[0x00, 0xff]), "00ff");
    }

    /// 端到端：把一段中文加密成密文、包进和截图同样的 JSON 壳子里，
    /// 再让面板的「自动取密文 + 解密」走一遍完整链路。
    #[test]
    fn screenshot_shaped_response_round_trips_end_to_end() {
        let config = Config {
            key: *b"0123456789abcdef",
            iv: *b"fedcba9876543210",
            mode: Mode::Cbc,
            padding: Padding::Pkcs7,
        };
        // 1673 字节量级的明文（截图里 data 大约这么大）。
        let plaintext = "房间数据：".to_string() + &"号".repeat(820);
        let cipher = encrypt(plaintext.as_bytes(), &config);
        assert_eq!(cipher.len() % 16, 0);

        let body = format!(
            r#"{{"code":200,"msg":"查询成功","data":"{}"}}"#,
            encode_base64(&cipher)
        );

        let extracted = extract_cipher(&body).expect("应当自动认出 data 里的密文");
        let bytes = base64_decode(&extracted).expect("base64 应当能解");
        assert_eq!(bytes.len() % 16, 0);
        let decrypted = decrypt(&bytes, &config).expect("应当能解出明文");
        assert_eq!(String::from_utf8(decrypted).unwrap(), plaintext);
    }

    /// 测试里要造 base64，用一份最小实现，不把它们塞进生产代码。
    fn encode_base64(input: &[u8]) -> String {
        const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in input.chunks(3) {
            let a = chunk[0] as u32;
            let b = chunk.get(1).copied().unwrap_or(0) as u32;
            let c = chunk.get(2).copied().unwrap_or(0) as u32;
            let triple = (a << 16) | (b << 8) | c;
            out.push(TABLE[(triple >> 18) as usize & 0x3f] as char);
            out.push(TABLE[(triple >> 12) as usize & 0x3f] as char);
            out.push(if chunk.len() > 1 {
                TABLE[(triple >> 6) as usize & 0x3f] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                TABLE[triple as usize & 0x3f] as char
            } else {
                '='
            });
        }
        out
    }
}
