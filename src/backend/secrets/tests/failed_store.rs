use super::*;

#[test]
fn platform_failure_releases_the_cached_store_but_denial_keeps_it() {
    let test = "platform_failure_releases_the_cached_store_but_denial_keeps_it";
    if !crate::alone(module_path!(), test) {
        return;
    }
    keyring::set_default_store(keyring::mock::Store::new().unwrap());
    let denied = keyring::Error::NoStorageAccess("locked".into());
    assert!(matches!(refused_on(denied, true), KeyRefusal::Denied(_)));
    assert!(keyring::get_default_store().is_some());
    let failed = keyring::Error::PlatformFailure("daemon restarted".into());
    assert!(matches!(refused_on(failed, true), KeyRefusal::NoStore(_)));
    assert!(keyring::get_default_store().is_none());
    keyring::set_default_store(keyring::mock::Store::new().unwrap());
    let failed = keyring::Error::PlatformFailure("provider stopped".into());
    assert!(matches!(refused_on(failed, false), KeyRefusal::Denied(_)));
    assert!(keyring::get_default_store().is_none());
}
