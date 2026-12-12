use photonix_update::{detect_flavor, managed_explanation, poll_allowed, InstallFlavor};

#[test]
fn managed_flavor_never_polls() {
    std::env::set_var("PHOTONIX_UPDATE_EXPLANATION", "managed by apt");
    assert_eq!(detect_flavor(), InstallFlavor::Managed);
    assert!(!poll_allowed(InstallFlavor::Managed, true));
    std::env::remove_var("PHOTONIX_UPDATE_EXPLANATION");
    let _ = managed_explanation();
}
