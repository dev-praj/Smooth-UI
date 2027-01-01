//! Per-user Windows data protection. The plaintext is never written to disk.
use windows::core::PCWSTR;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};

fn transform(input: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    let size = u32::try_from(input.len()).map_err(|_| "Data is too large")?;
    let source = CRYPT_INTEGER_BLOB { cbData: size, pbData: input.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        let result = if protect {
            CryptProtectData(&source, PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&source, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        result.map_err(|e| e.to_string())?;
        let bytes = if out.cbData == 0 { Vec::new() } else { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() };
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        Ok(bytes)
    }
}

pub fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
    transform(data, true)
}

pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
    transform(data, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_round_trip_and_rejects_invalid_data() {
        let plaintext = b"private voice conversation";
        let encrypted = protect(plaintext).unwrap();
        assert_ne!(encrypted, plaintext);
        assert_eq!(unprotect(&encrypted).unwrap(), plaintext);
        assert!(unprotect(b"invalid data").is_err());
    }
}
