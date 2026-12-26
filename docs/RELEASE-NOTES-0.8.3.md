# Logos Pioneers 0.8.3: release notes

App 0.8.3 with helper `pioneers-cli` 0.3.4. The wallet module `logos_pioneers_core` stays 0.6.2.
Built on 0.8.2: everything in its notes still applies.

## Linux: reading the network without the system's certificates

On Linux, the helper read the network only through the system's certificate store. When that store
was missing, or `SSL_CERT_FILE` or `SSL_CERT_DIR` pointed somewhere wrong, every read failed with
"Could not reach the network to check your account.", even though the network was fine.

- The helper now carries Mozilla's list of root certificates and uses it when the system's store
  can't be read, so these reads work on such a machine.
- Certificates are still checked as before: a self-signed certificate or one for another host is
  refused.
- A read that still fails now ends with the real reason (for example a certificate or connection
  error), so a report can say what went wrong.

On macOS nothing changes for the person using the app; the Mac package carries the new helper too.

## Known limits

- The fix is tested with the helper's own tests on Linux and macOS and with live reads of the
  testnet (good certificates, none, a wrong `SSL_CERT_FILE`, a wrong `SSL_CERT_DIR`). A full claim
  from a Linux machine without certificates has not been run yet.
