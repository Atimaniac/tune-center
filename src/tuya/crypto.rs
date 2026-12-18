//! Kryptografia dla Tuya przez systemowe CNG (BCrypt) i DPAPI - bez
//! dodatkowych bibliotek: AES-128-ECB z dopełnieniem PKCS#7 (protokół
//! lokalny), SHA-256 i HMAC-SHA256 (podpis zapytań do chmury), MD5 (klucz
//! rozgłoszeń UDP), CRC-32 (suma ramki) i szyfrowanie kluczy kontem Windows.

/// CRC-32 (IEEE, jak w zip) - suma kontrolna ramki protokołu 3.3.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

fn pad(data: &[u8]) -> Vec<u8> {
    let n = 16 - data.len() % 16;
    let mut out = data.to_vec();
    out.extend(std::iter::repeat_n(n as u8, n));
    out
}

fn unpad(mut data: Vec<u8>) -> Result<Vec<u8>, String> {
    let n = *data.last().ok_or("puste dane")? as usize;
    if n == 0 || n > 16 || n > data.len() || !data[data.len() - n..].iter().all(|&b| b as usize == n) {
        return Err("złe dopełnienie AES (inny klucz?)".into());
    }
    data.truncate(data.len() - n);
    Ok(data)
}

#[cfg(windows)]
mod cng {
    use std::sync::OnceLock;
    use windows::Win32::Security::Cryptography::*;

    fn provider(cell: &'static OnceLock<Option<usize>>, alg: windows::core::PCWSTR, flags: u32, ecb: bool) -> Result<BCRYPT_ALG_HANDLE, String> {
        let h = cell.get_or_init(|| {
            // SAFETY: otwarcie dostawcy; uchwyt żyje do końca programu.
            unsafe {
                let mut h = BCRYPT_ALG_HANDLE::default();
                if BCryptOpenAlgorithmProvider(&mut h, alg, None, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(flags)).is_err() {
                    return None;
                }
                if ecb {
                    let mode: Vec<u8> = "ChainingModeECB\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
                    if BCryptSetProperty(h.into(), BCRYPT_CHAINING_MODE, &mode, 0).is_err() {
                        return None;
                    }
                }
                Some(h.0 as usize)
            }
        });
        Ok(BCRYPT_ALG_HANDLE(h.ok_or("brak algorytmu w CNG")? as *mut core::ffi::c_void))
    }

    /// AES-ECB bez dopełnienia; `data` - wielokrotność 16 B.
    pub fn aes(key: &[u8], data: &[u8], encrypt: bool) -> Result<Vec<u8>, String> {
        static ALG: OnceLock<Option<usize>> = OnceLock::new();
        let alg = provider(&ALG, BCRYPT_AES_ALGORITHM, 0, true)?;
        let mut out = vec![0u8; data.len()];
        // SAFETY: klucz tworzony i niszczony tutaj; bufory należą do funkcji.
        unsafe {
            let mut k = BCRYPT_KEY_HANDLE::default();
            BCryptGenerateSymmetricKey(alg, &mut k, None, key, 0).ok().map_err(|e| e.message())?;
            let mut written = 0u32;
            let r = if encrypt {
                BCryptEncrypt(k, Some(data), None, None, Some(&mut out), &mut written, BCRYPT_FLAGS(0))
            } else {
                BCryptDecrypt(k, Some(data), None, None, Some(&mut out), &mut written, BCRYPT_FLAGS(0))
            };
            let _ = BCryptDestroyKey(k);
            r.ok().map_err(|e| e.message())?;
        }
        Ok(out)
    }

    pub fn hash(kind: &str, secret: Option<&[u8]>, data: &[u8]) -> Result<Vec<u8>, String> {
        static SHA: OnceLock<Option<usize>> = OnceLock::new();
        static HMAC: OnceLock<Option<usize>> = OnceLock::new();
        static MD5: OnceLock<Option<usize>> = OnceLock::new();
        let (alg, len) = match (kind, secret.is_some()) {
            ("md5", _) => (provider(&MD5, BCRYPT_MD5_ALGORITHM, 0, false)?, 16),
            (_, false) => (provider(&SHA, BCRYPT_SHA256_ALGORITHM, 0, false)?, 32),
            (_, true) => (provider(&HMAC, BCRYPT_SHA256_ALGORITHM, BCRYPT_ALG_HANDLE_HMAC_FLAG.0, false)?, 32),
        };
        let mut out = vec![0u8; len];
        // SAFETY: jednorazowe skrócenie danych do bufora tej funkcji.
        unsafe { BCryptHash(alg, secret, data, &mut out).ok().map_err(|e| e.message())? };
        Ok(out)
    }

    fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 }
    }

    /// DPAPI: szyfrowanie dla bieżącego konta Windows.
    pub fn protect(data: &[u8], encrypt: bool) -> Result<Vec<u8>, String> {
        let input = blob(data);
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: wejście żyje do końca wywołania; wynik zwalnia LocalFree.
        unsafe {
            if encrypt {
                CryptProtectData(&input, windows::core::PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
            } else {
                CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
            }
            .map_err(|e| e.message())?;
            let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(out.pbData as *mut core::ffi::c_void)));
            Ok(v)
        }
    }
}

#[cfg(windows)]
pub fn aes_encrypt(key: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    cng::aes(key, &pad(data), true)
}

#[cfg(windows)]
pub fn aes_decrypt(key: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    if data.is_empty() || data.len() % 16 != 0 {
        return Err("dane AES nie są wielokrotnością 16 B".into());
    }
    unpad(cng::aes(key, data, false)?)
}

#[cfg(windows)]
pub fn sha256(data: &[u8]) -> Vec<u8> {
    cng::hash("sha256", None, data).unwrap_or_default()
}

#[cfg(windows)]
pub fn hmac_sha256(secret: &[u8], data: &[u8]) -> Vec<u8> {
    cng::hash("sha256", Some(secret), data).unwrap_or_default()
}

#[cfg(windows)]
pub fn md5(data: &[u8]) -> Vec<u8> {
    cng::hash("md5", None, data).unwrap_or_default()
}

/// Tekst zaszyfrowany dla bieżącego konta Windows (DPAPI), zapisany szesnastkowo.
#[cfg(windows)]
pub fn seal(text: &str) -> Result<String, String> {
    Ok(hex(&cng::protect(text.as_bytes(), true)?))
}

#[cfg(windows)]
pub fn unseal(sealed: &str) -> Result<String, String> {
    let bytes = unhex(sealed).ok_or("zły zapis klucza")?;
    String::from_utf8(cng::protect(&bytes, false)?).map_err(|e| e.to_string())
}

#[cfg(not(windows))]
pub fn aes_encrypt(_: &[u8], d: &[u8]) -> Result<Vec<u8>, String> { Ok(pad(d)) }
#[cfg(not(windows))]
pub fn aes_decrypt(_: &[u8], d: &[u8]) -> Result<Vec<u8>, String> { unpad(d.to_vec()) }
#[cfg(not(windows))]
pub fn sha256(_: &[u8]) -> Vec<u8> { vec![0; 32] }
#[cfg(not(windows))]
pub fn hmac_sha256(_: &[u8], _: &[u8]) -> Vec<u8> { vec![0; 32] }
#[cfg(not(windows))]
pub fn md5(_: &[u8]) -> Vec<u8> { vec![0; 16] }
#[cfg(not(windows))]
pub fn seal(t: &str) -> Result<String, String> { Ok(hex(t.as_bytes())) }
#[cfg(not(windows))]
pub fn unseal(s: &str) -> Result<String, String> { String::from_utf8(unhex(s).ok_or("?")?).map_err(|e| e.to_string()) }

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn known_values() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(hex(&sha256(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hex(&md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        // RFC 4231, przypadek 2.
        assert_eq!(hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    }

    #[test]
    fn aes_round_trip_and_known_block() {
        let key = b"0123456789abcdef";
        let enc = aes_encrypt(key, br#"{"a":1}"#).unwrap();
        assert_eq!(enc.len(), 16);
        assert_eq!(aes_decrypt(key, &enc).unwrap(), br#"{"a":1}"#);
        assert!(aes_decrypt(b"fedcba9876543210", &enc).is_err() || aes_decrypt(b"fedcba9876543210", &enc).unwrap() != br#"{"a":1}"#);
        // FIPS-197 C.1 (AES-128, jeden blok, bez dopełnienia).
        let k = unhex("000102030405060708090a0b0c0d0e0f").unwrap();
        let p = unhex("00112233445566778899aabbccddeeff").unwrap();
        assert_eq!(hex(&cng::aes(&k, &p, true).unwrap()), "69c4e0d86a7b0430d8cdb78070b4c55a");
    }

    #[test]
    fn dpapi_round_trip() {
        let s = seal("tajny klucz").unwrap();
        assert!(!s.contains("tajny"));
        assert_eq!(unseal(&s).unwrap(), "tajny klucz");
    }
}
