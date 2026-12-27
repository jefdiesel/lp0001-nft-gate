// SPDX-License-Identifier: MIT OR Apache-2.0
//! Certificates for the Linux client (0.3.4).
//!
//! The wallet's RPC client trusts only the system's certificates on Linux. With `SSL_CERT_FILE`
//! or `SSL_CERT_DIR` set to a path that isn't there (an AppImage or a shell profile can do that),
//! or with no `ca-certificates` package, it has none, and every read fails as "client error
//! (Connect)". [`install`] gives it the system's certificates plus Mozilla's, which the core's
//! own requests already trust. macOS verifies with the system and is left alone.

/// Points `SSL_CERT_FILE` at the merged certificates, held in memory (no file on disk that
/// another program could change). On any failure the environment stays as it was.
///
/// Call it first in `main`, before any thread starts: it changes the environment.
#[cfg(target_os = "linux")]
pub fn install() {
    if let Err(e) = linux::install() {
        eprintln!("certificates: using the system's only: {e}");
    }
}

#[cfg(not(target_os = "linux"))]
pub fn install() {}

#[cfg(target_os = "linux")]
mod linux {
    use std::fs::File;
    use std::io::{self, Write};
    use std::os::fd::{FromRawFd, IntoRawFd};

    use base64::{engine::general_purpose::STANDARD, Engine as _};

    pub fn install() -> io::Result<()> {
        // SAFETY: a valid C string and a known flag; the result is checked.
        let fd = unsafe { libc::memfd_create(c"pioneers-certs".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `fd` was just created and nothing else owns it.
        let mut file = unsafe { File::from_raw_fd(fd) };
        file.write_all(merged_pem().as_bytes())?;
        let path = format!("/proc/self/fd/{fd}");
        File::open(&path)?;
        // Each new RPC client reads it again, so it stays open until the program ends.
        let _ = file.into_raw_fd();
        std::env::set_var("SSL_CERT_FILE", path);
        std::env::remove_var("SSL_CERT_DIR");
        Ok(())
    }

    /// What the environment or the system gives, then Mozilla's.
    fn merged_pem() -> String {
        let system = rustls_native_certs::load_native_certs().certs;
        let mut pem = String::new();
        for der in system
            .iter()
            .chain(webpki_root_certs::TLS_SERVER_ROOT_CERTS)
        {
            pem.push_str("-----BEGIN CERTIFICATE-----\n");
            let body = STANDARD.encode(der.as_ref());
            for line in body.as_bytes().chunks(64) {
                pem.push_str(std::str::from_utf8(line).expect("base64 is ASCII"));
                pem.push('\n');
            }
            pem.push_str("-----END CERTIFICATE-----\n");
        }
        pem
    }

    #[cfg(test)]
    mod tests {
        /// The only test that touches these variables.
        #[test]
        fn a_bad_ssl_cert_file_still_leaves_certificates() {
            std::env::set_var("SSL_CERT_FILE", "/nonexistent.pem");
            std::env::set_var("SSL_CERT_DIR", "/nonexistent");
            assert!(rustls_native_certs::load_native_certs().certs.is_empty());
            super::install().unwrap();
            for _ in 0..2 {
                let got = rustls_native_certs::load_native_certs();
                assert!(got.errors.is_empty(), "{:?}", got.errors);
                assert_eq!(
                    got.certs.len(),
                    webpki_root_certs::TLS_SERVER_ROOT_CERTS.len()
                );
            }
        }
    }
}
