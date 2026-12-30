//! Pure-Rust SHA-256, HMAC-SHA256, CSPRNG, and Wi-Fi PIN authentication helpers.
//! Zero external crate dependencies so `windows-host` stays lightweight and self-contained.

use anyhow::Result;

pub const AUTH_NONCE_LEN: usize = 32;
pub const AUTH_DIGEST_LEN: usize = 32;
pub const AUTH_DOMAIN_PREFIX: &[u8] = b"MillerWire-v1-Auth:";
pub const MIN_PIN_LEN: usize = 4;

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Computes SHA-256 (FIPS 180-4) over `data`.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 9 + 64);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0x00);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for chunk in padded.chunks_exact(64) {
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let mut a = h[0];
        let mut b = h[1];
        let mut c = h[2];
        let mut d = h[3];
        let mut e = h[4];
        let mut f = h[5];
        let mut g = h[6];
        let mut hh = h[7];

        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// Computes HMAC-SHA256 (RFC 2104) with `key` over `data`.
pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let hashed = sha256(key);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = Vec::with_capacity(BLOCK_SIZE + data.len());
    let mut opad = [0u8; BLOCK_SIZE + 32];
    for i in 0..BLOCK_SIZE {
        ipad.push(key_block[i] ^ 0x36);
        opad[i] = key_block[i] ^ 0x5c;
    }
    ipad.extend_from_slice(data);
    let inner = sha256(&ipad);
    opad[BLOCK_SIZE..].copy_from_slice(&inner);
    sha256(&opad)
}

/// Computes `HMAC-SHA256(pin, "MillerWire-v1-Auth:" || nonce)`.
pub fn compute_auth_response(pin: &str, nonce: &[u8; AUTH_NONCE_LEN]) -> [u8; AUTH_DIGEST_LEN] {
    let mut msg = Vec::with_capacity(AUTH_DOMAIN_PREFIX.len() + AUTH_NONCE_LEN);
    msg.extend_from_slice(AUTH_DOMAIN_PREFIX);
    msg.extend_from_slice(nonce);
    hmac_sha256(pin.as_bytes(), &msg)
}

/// Compares two byte slices in constant time with respect to their contents.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Verifies a client's challenge-response digest against `pin` and `nonce`.
pub fn verify_auth_response(pin: &str, nonce: &[u8; AUTH_NONCE_LEN], response: &[u8]) -> bool {
    if response.len() != AUTH_DIGEST_LEN {
        return false;
    }
    let expected = compute_auth_response(pin, nonce);
    constant_time_eq(&expected, response)
}

#[cfg(windows)]
fn fill_random_bytes(buf: &mut [u8]) -> Result<()> {
    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptGenRandom(
            h_algorithm: *mut std::ffi::c_void,
            pb_buffer: *mut u8,
            cb_buffer: u32,
            dw_flags: u32,
        ) -> i32;
    }

    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status < 0 {
        anyhow::bail!("BCryptGenRandom failed with NTSTATUS 0x{:08x}", status as u32);
    }
    Ok(())
}

#[cfg(unix)]
fn fill_random_bytes(buf: &mut [u8]) -> Result<()> {
    use std::io::Read;
    let mut f = std::fs::File::open("/dev/urandom")?;
    f.read_exact(buf)?;
    Ok(())
}

/// Generates a cryptographically strong 32-byte authentication nonce.
pub fn generate_nonce() -> Result<[u8; AUTH_NONCE_LEN]> {
    let mut nonce = [0u8; AUTH_NONCE_LEN];
    fill_random_bytes(&mut nonce)?;
    Ok(nonce)
}

/// Generates a uniformly distributed random 6-digit numeric PIN (`"000000"`..=`"999999"`).
pub fn generate_pin() -> Result<String> {
    let mut bytes = [0u8; 4];
    let limit = u32::MAX - (u32::MAX % 1_000_000);
    loop {
        fill_random_bytes(&mut bytes)?;
        let val = u32::from_be_bytes(bytes);
        if val < limit {
            return Ok(format!("{:06}", val % 1_000_000));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_hex(bytes: &[u8]) -> String {
        let mut s = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            s.push_str(&format!("{b:02x}"));
        }
        s
    }

    #[test]
    fn hmac_sha256_rfc4231_vectors() {
        // Test Case 1
        let key1 = [0x0bu8; 20];
        let data1 = b"Hi There";
        assert_eq!(
            to_hex(&hmac_sha256(&key1, data1)),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );

        // Test Case 2
        let key2 = b"Jefe";
        let data2 = b"what do ya want for nothing?";
        assert_eq!(
            to_hex(&hmac_sha256(key2, data2)),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn miller_auth_cross_language_vector() {
        let mut nonce = [0u8; AUTH_NONCE_LEN];
        for (i, b) in nonce.iter_mut().enumerate() {
            *b = i as u8;
        }
        let digest = compute_auth_response("123456", &nonce);
        assert_eq!(
            to_hex(&digest),
            "e8ac8223210f8a3cf064eedce22cabefd37e79b060cb60d3e8c72fe1a13b3e26"
        );
        assert!(verify_auth_response("123456", &nonce, &digest));

        let mut tampered = digest;
        tampered[0] ^= 0x01;
        assert!(!verify_auth_response("123456", &nonce, &tampered));
        assert!(!verify_auth_response("654321", &nonce, &digest));
        assert!(!verify_auth_response("123456", &nonce, &digest[..16]));
    }

    #[test]
    fn csprng_nonce_and_pin() {
        let nonce = generate_nonce().unwrap();
        assert_eq!(nonce.len(), AUTH_NONCE_LEN);
        assert!(nonce.iter().any(|&b| b != 0));

        let pin = generate_pin().unwrap();
        assert_eq!(pin.len(), 6);
        assert!(pin.bytes().all(|b| b.is_ascii_digit()));
    }
}
