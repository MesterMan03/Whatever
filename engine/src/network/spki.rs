//! Extract the original DER SubjectPublicKeyInfo for existing TOFU pins.
//! Security.framework has already parsed the certificate. No trust decision,
//! signature check or cryptography is implemented here.
pub(super) fn subject_public_key_info(cert: &[u8]) -> Option<&[u8]> {
    fn take<'a>(input: &mut &'a [u8], tag: u8) -> Option<&'a [u8]> {
        let (&kind, bytes) = input.split_first()?;
        if kind != tag {
            return None;
        }
        let (&len, mut data) = bytes.split_first()?;
        let size = match len {
            0..=127 => len as usize,
            129..=132 => {
                let (length, rest) = data.split_at_checked(usize::from(len - 128))?;
                if length.first() == Some(&0) {
                    return None;
                }
                data = rest;
                let n = length
                    .iter()
                    .fold(0usize, |n, &b| (n << 8) | usize::from(b));
                if n < 128 {
                    return None;
                }
                n
            }
            _ => return None,
        };
        let (body, rest) = data.split_at_checked(size)?;
        *input = rest;
        Some(body)
    }
    let mut certificate = cert;
    let mut outer = take(&mut certificate, 0x30)?;
    let mut body = take(&mut outer, 0x30)?;
    if body.first() == Some(&0xa0) {
        take(&mut body, 0xa0)?;
    }
    for tag in [0x02, 0x30, 0x30, 0x30, 0x30] {
        take(&mut body, tag)?;
    }
    let raw = body;
    let mut key = take(&mut body, 0x30)?;
    take(&mut key, 0x30)?;
    take(&mut key, 0x03)?;
    key.is_empty().then_some(&raw[..raw.len() - body.len()])
}

#[cfg(all(test, not(target_os = "ios")))]
#[test]
fn pins_match_the_desktop_verifier_and_reject_truncation() -> anyhow::Result<()> {
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])?;
    let der = certificate.cert.der();
    let desktop = rustls::server::ParsedCertificate::try_from(der)?;
    assert_eq!(
        subject_public_key_info(der),
        Some(desktop.subject_public_key_info().as_ref())
    );
    for n in 0..der.len() {
        assert!(subject_public_key_info(&der[..n]).is_none());
    }
    Ok(())
}
