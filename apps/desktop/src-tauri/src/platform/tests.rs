use super::{
    os_actions::{linux_notification_args, macos_notification_args},
    updates::{select_release_asset, GithubReleaseAsset},
    *,
};

#[test]
fn compares_release_versions_cleanly() {
    assert!(is_newer_version("0.1.0", "v0.2.0"));
    assert!(is_newer_version("0.1.0", "0.1.1"));
    assert!(is_newer_version("0.9.9", "1.0.0"));
    assert!(!is_newer_version("0.1.0", "v0.1.0"));
    assert!(!is_newer_version("0.2.0", "0.1.9"));
    assert!(!is_newer_version("0.1.0", "invalid"));
}

#[test]
fn rejects_non_http_external_urls() {
    assert!(open_external_url("javascript:alert(1)").is_err());
    assert!(open_external_url("file:///etc/passwd").is_err());
    assert!(open_external_url("https://example.com/?a=1&calc.exe").is_err());
    assert!(open_external_url("https://example.com/foo bar").is_err());
}

#[test]
fn default_microphone_detection_never_panics() {
    let detected = detect_default_microphone_name();
    if let Some(name) = detected {
        assert!(!name.trim().is_empty());
    }
}

#[test]
fn selects_platform_release_assets_and_validates_urls_and_hashes() {
    assert!(is_allowed_release_url(
        "https://github.com/perlyer/Voxi/releases/download/v0.3.0/Voxi_0.3.0_aarch64.dmg"
    ));
    assert!(!is_allowed_release_url(
        "https://objects.githubusercontent.com/github-production-release-asset-123/file"
    ));
    assert!(!is_allowed_release_url("https://evil.example.com/Voxi.dmg"));
    assert!(!is_allowed_release_url(
        "http://github.com/perlyer/Voxi/releases/download/v0.3.0/Voxi.dmg"
    ));
    assert!(!is_allowed_release_url(
        "https://github.com/perlyer/Voxi/archive/main.zip"
    ));
    assert!(is_safe_asset_name("Voxi_0.3.0_aarch64.dmg"));
    assert!(!is_safe_asset_name("../Voxi.dmg"));
    assert!(!is_safe_asset_name("a/b.dmg"));

    assert_eq!(
        parse_sha256_text(
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789ABCDEF  Voxi.dmg\n"
        ),
        Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".to_owned())
    );
    assert_eq!(parse_sha256_text("not-a-hash Voxi.dmg"), None);

    let assets = vec![
            GithubReleaseAsset {
                name: "Voxi_0.3.0_aarch64.dmg".to_owned(),
                browser_download_url:
                    "https://github.com/perlyer/voxi/releases/download/v0.3.0/Voxi_0.3.0_aarch64.dmg"
                        .to_owned(),
                size: Some(25_000_000),
            },
            GithubReleaseAsset {
                name: "Voxi_0.3.0_aarch64.dmg.sha256".to_owned(),
                browser_download_url:
                    "https://github.com/perlyer/voxi/releases/download/v0.3.0/Voxi_0.3.0_aarch64.dmg.sha256"
                        .to_owned(),
                size: Some(90),
            },
            GithubReleaseAsset {
                name: "Voxi_0.3.0_x64-setup.exe".to_owned(),
                browser_download_url:
                    "https://github.com/perlyer/voxi/releases/download/v0.3.0/Voxi_0.3.0_x64-setup.exe"
                        .to_owned(),
                size: Some(30_000_000),
            },
            GithubReleaseAsset {
                name: "Voxi_0.3.0_amd64.AppImage".to_owned(),
                browser_download_url:
                    "https://github.com/perlyer/voxi/releases/download/v0.3.0/Voxi_0.3.0_amd64.AppImage"
                        .to_owned(),
                size: Some(40_000_000),
            },
        ];

    let mac = select_release_asset(&assets, "macos", "aarch64").unwrap();
    assert_eq!(mac.1, "Voxi_0.3.0_aarch64.dmg");
    assert!(mac.3.unwrap().ends_with(".dmg.sha256"));

    let win = select_release_asset(&assets, "windows", "x86_64").unwrap();
    assert_eq!(win.1, "Voxi_0.3.0_x64-setup.exe");

    let lin = select_release_asset(&assets, "linux", "x86_64").unwrap();
    assert_eq!(lin.1, "Voxi_0.3.0_amd64.AppImage");
}

#[test]
fn notification_args_separate_options_from_untrusted_text() {
    let mac = macos_notification_args("Voxi", "-e");
    assert_eq!(mac[6], "--");
    assert_eq!(mac[7], "-e");
    assert_eq!(mac[8], "Voxi");

    let lin = linux_notification_args("-u", "body");
    assert_eq!(lin, ["--", "-u", "body"]);
}
