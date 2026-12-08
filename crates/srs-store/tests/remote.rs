//! The remote store's URLs and value encoding; talking to a server is
//! checked by `bun run test:remote --stub` with `SRS_IMPL_STORE=rust`.

use srs_store::remote::base_url;

#[test]
fn turso_urls_become_https() {
    assert_eq!(
        base_url("libsql://db-org.turso.io"),
        "https://db-org.turso.io"
    );
    assert_eq!(
        base_url("turso://db-org.turso.io/"),
        "https://db-org.turso.io"
    );
    assert_eq!(base_url("http://127.0.0.1:8080/"), "http://127.0.0.1:8080");
}
