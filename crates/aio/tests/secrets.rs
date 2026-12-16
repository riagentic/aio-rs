use aio::secrets::{delete, get, set, set_biometric};

#[test]
fn a_test_keeps_its_secrets_in_its_own_world_never_the_os_store() {
    let world = aio::paths::sandbox().unwrap();
    aio::rt().block_on(async {
        assert!(get("session").await.unwrap().is_none());
        set("session", b"k1").await.unwrap();
        set("session", b"k2").await.unwrap();
        assert_eq!(&*get("session").await.unwrap().unwrap(), b"k2", "set replaces");
        set_biometric("pin", b"1234").await.unwrap();
        assert_eq!(&*get("pin").await.unwrap().unwrap(), b"1234", "a test stands in for the fingerprint");
        set("empty", b"").await.unwrap();
        assert_eq!(get("empty").await.unwrap().unwrap().len(), 0);
        delete("session").await.unwrap();
        delete("session").await.unwrap();
        assert!(get("session").await.unwrap().is_none());
    });
    let dir = aio::paths::app_dirs().unwrap().data.join("secrets");
    assert!(dir.starts_with(world.root()), "under the sandbox: {}", dir.display());
    assert_eq!(std::fs::read(dir.join("s_pin")).unwrap(), b"p\x011234");
}
