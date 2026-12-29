#[cfg(unix)]
use super::discovery::{collect_part_files, find_file_recursive};
#[cfg(unix)]
use super::download::extract_tar_reader_safely;
use super::{
    download::{is_allowed_asset_url, validate_rel_path, validate_rel_symlink},
    *,
};
#[cfg(unix)]
use std::io;
use std::io::Write;

#[test]
fn model_catalog_has_valid_64_char_sha256_hashes() {
    for model in ModelId::ALL {
        let spec = model.spec();
        assert_eq!(spec.sha256.len(), 64);
        assert!(spec.sha256.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(model.download_url().starts_with("https://huggingface.co/"));
        for file in model.files() {
            assert_eq!(file.sha256.len(), 64);
            assert!(file.sha256.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(file.url.starts_with("https://huggingface.co/"));
            assert!(file.size_bytes > 0);
        }
    }
}

#[test]
fn finds_and_removes_single_and_multifile_models() {
    let tmp = tempfile::tempdir().unwrap();
    let assets = WhisperAssets::new(tmp.path());
    assert!(assets.installed_models().is_empty());

    fs::create_dir_all(assets.models_dir()).unwrap();
    fs::write(assets.model_path(ModelId::Base), b"ggml").unwrap();
    fs::write(assets.model_path(ModelId::Small), b"").unwrap();

    let ctc_dir = assets.model_path(ModelId::GigaAmV3E2eCtc);
    fs::create_dir_all(&ctc_dir).unwrap();
    fs::write(ctc_dir.join("model.int8.onnx"), b"onnx").unwrap();
    assert!(!assets.has_model(ModelId::GigaAmV3E2eCtc));
    fs::write(ctc_dir.join("tokens.txt"), b"tok").unwrap();

    assert_eq!(
        assets.installed_models(),
        vec![ModelId::Base, ModelId::GigaAmV3E2eCtc]
    );
    assert_eq!(assets.model_size_bytes(ModelId::Base), 4);
    assert_eq!(assets.model_size_bytes(ModelId::GigaAmV3E2eCtc), 7);

    assets.remove_model(ModelId::GigaAmV3E2eCtc).unwrap();
    assert!(!assets.has_model(ModelId::GigaAmV3E2eCtc));
    assert_eq!(assets.installed_models(), vec![ModelId::Base]);
}

#[test]
fn zip_slip_entries_are_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let zip_path = tmp.path().join("evil.zip");
    {
        let file = fs::File::create(&zip_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        writer.start_file("../escape.txt", opts).unwrap();
        writer.write_all(b"nope").unwrap();
        writer.finish().unwrap();
    }
    let dest = tmp.path().join("out");
    fs::create_dir_all(&dest).unwrap();
    assert!(extract_zip_safely(&zip_path, &dest).is_err());
}

#[test]
fn rejects_symlink_and_path_traversal_validation() {
    let dest = Path::new("/tmp/voxi-test-root");
    assert!(validate_rel_path(Path::new("../outside")).is_err());
    assert!(validate_rel_symlink(
        &dest.join("bin/lib.dylib"),
        dest,
        Path::new("../../outside.dylib")
    )
    .is_err());
    assert!(validate_rel_symlink(
        &dest.join("lib/liba.dylib"),
        dest,
        Path::new("liba.1.dylib")
    )
    .is_ok());
}

#[cfg(unix)]
#[test]
fn tar_four_entry_symlink_slip_attack_is_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let outside = tmp.path().join("outside.txt");
    fs::write(&outside, b"original").unwrap();
    let dest = tmp.path().join("dest");
    fs::create_dir_all(&dest).unwrap();

    let mut tar_bytes = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut tar_bytes);

        let mut dir_hdr = tar::Header::new_gnu();
        dir_hdr.set_entry_type(tar::EntryType::Directory);
        dir_hdr.set_size(0);
        dir_hdr.set_mode(0o755);
        dir_hdr.set_cksum();
        builder
            .append_data(&mut dir_hdr, "a/b/c", io::empty())
            .unwrap();

        let mut link1 = tar::Header::new_gnu();
        link1.set_entry_type(tar::EntryType::Symlink);
        link1.set_size(0);
        link1.set_mode(0o777);
        builder
            .append_link(&mut link1, "a/b/c/d", "../../..")
            .unwrap();

        let mut link2 = tar::Header::new_gnu();
        link2.set_entry_type(tar::EntryType::Symlink);
        link2.set_size(0);
        link2.set_mode(0o777);
        builder
            .append_link(&mut link2, "a/b/c/d/evil", "../outside.txt")
            .unwrap();

        let payload = b"PWNED";
        let mut file_hdr = tar::Header::new_gnu();
        file_hdr.set_entry_type(tar::EntryType::Regular);
        file_hdr.set_size(payload.len() as u64);
        file_hdr.set_mode(0o755);
        file_hdr.set_cksum();
        builder
            .append_data(&mut file_hdr, "evil", &payload[..])
            .unwrap();
        builder.finish().unwrap();
    }

    assert!(extract_tar_reader_safely(io::Cursor::new(tar_bytes), &dest).is_err());
    assert_eq!(fs::read(&outside).unwrap(), b"original");
}

#[test]
fn part_files_size_and_removal_handle_downloading_directories() {
    let tmp = tempfile::tempdir().unwrap();
    let assets = WhisperAssets::new(tmp.path());
    fs::create_dir_all(assets.models_dir()).unwrap();
    fs::write(assets.models_dir().join("model.gguf.part"), vec![1u8; 100]).unwrap();
    let dl_dir = assets.models_dir().join("giga_am.downloading");
    fs::create_dir_all(&dl_dir).unwrap();
    fs::write(dl_dir.join("encoder.onnx"), vec![2u8; 250]).unwrap();

    assert_eq!(assets.part_files_size_bytes(), 350);
    assets.remove_part_files().unwrap();
    assert_eq!(assets.part_files_size_bytes(), 0);
    assert!(!dl_dir.exists());
    assert!(!assets.models_dir().join("model.gguf.part").exists());
}

#[cfg(unix)]
#[test]
fn directory_walks_skip_symlink_cycles() {
    let tmp = tempfile::tempdir().unwrap();
    let sub = tmp.path().join("sub");
    fs::create_dir_all(&sub).unwrap();
    std::os::unix::fs::symlink(tmp.path(), sub.join("loop")).unwrap();

    assert!(collect_part_files(tmp.path()).is_empty());
    assert!(find_file_recursive(tmp.path(), "nonexistent.bin").is_none());
    assert_eq!(path_size_bytes(tmp.path()), 0);
}

#[test]
fn diarization_catalog_has_pinned_urls_and_valid_sha256_hashes() {
    assert!(!DIARIZATION_MODELS.is_empty());
    for model in DIARIZATION_MODELS {
        let sha = model
            .sha256
            .unwrap_or_else(|| panic!("diarization model {} missing sha256", model.id));
        assert_eq!(
            sha.len(),
            64,
            "diarization model {} sha256 length must be 64",
            model.id
        );
        assert!(
            sha.chars().all(|c| c.is_ascii_hexdigit()),
            "diarization model {} sha256 must be hex",
            model.id
        );
        assert!(
            !model.url.contains("/resolve/main/"),
            "diarization model {} must pin an immutable revision instead of /resolve/main/",
            model.id
        );
        assert!(
            is_allowed_asset_url(model.url),
            "diarization model {} URL must be on an allowlisted HTTPS host: {}",
            model.id,
            model.url
        );
    }
}

#[test]
fn asset_download_url_allowlist_validates_cdn_redirect_hosts() {
    // Allowlisted HTTPS origin & CDN redirect targets (including HF Xet / LFS and GH release assets).
    assert!(is_allowed_asset_url(
        "https://huggingface.co/org/repo/resolve/abc/file.bin"
    ));
    assert!(is_allowed_asset_url(
        "https://us.aws.cdn.hf.co/xet-bridge-us/1234"
    ));
    assert!(is_allowed_asset_url("https://cdn-lfs.hf.co/repos/foo"));
    assert!(is_allowed_asset_url(
        "https://github.com/k2-fsa/sherpa-onnx/releases/download/v1/a.tar.bz2"
    ));
    assert!(is_allowed_asset_url(
        "https://release-assets.githubusercontent.com/github-production/1"
    ));
    assert!(is_allowed_asset_url(
        "https://objects.githubusercontent.com/github-production/1"
    ));

    // Untrusted schemes, spoofed suffixes, and credentialed URLs must be rejected.
    assert!(!is_allowed_asset_url(
        "http://huggingface.co/org/repo/file.bin"
    ));
    assert!(!is_allowed_asset_url("https://evil.example.com/file.bin"));
    assert!(!is_allowed_asset_url(
        "https://huggingface.co.evil.com/file.bin"
    ));
    assert!(!is_allowed_asset_url("https://hf.co.attacker.io/file.bin"));
    assert!(!is_allowed_asset_url(
        "https://user:pass@huggingface.co/file.bin"
    ));
}

#[cfg(unix)]
#[test]
fn chained_relative_symlinks_escaping_dest_are_rejected_while_lib_chains_succeed() {
    // 1. Forward-order 2-entry chain: `a/up -> ..` then `b -> a/up/../outside`.
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("dest_fwd");
    fs::create_dir_all(&dest).unwrap();
    let mut tar_fwd = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut tar_fwd);
        let mut d = tar::Header::new_gnu();
        d.set_entry_type(tar::EntryType::Directory);
        d.set_size(0);
        d.set_mode(0o755);
        d.set_cksum();
        builder.append_data(&mut d, "a", io::empty()).unwrap();

        let mut l1 = tar::Header::new_gnu();
        l1.set_entry_type(tar::EntryType::Symlink);
        l1.set_size(0);
        l1.set_mode(0o777);
        builder.append_link(&mut l1, "a/up", "..").unwrap();

        let mut l2 = tar::Header::new_gnu();
        l2.set_entry_type(tar::EntryType::Symlink);
        l2.set_size(0);
        l2.set_mode(0o777);
        builder
            .append_link(&mut l2, "b", "a/up/../outside")
            .unwrap();
        builder.finish().unwrap();
    }
    assert!(extract_tar_reader_safely(io::Cursor::new(tar_fwd), &dest).is_err());

    // 2. Direct call with an already-extracted intermediate symlink on disk.
    let tmp2 = tempfile::tempdir().unwrap();
    let dest2 = fs::canonicalize(tmp2.path()).unwrap();
    fs::create_dir_all(dest2.join("a")).unwrap();
    std::os::unix::fs::symlink("..", dest2.join("a/up")).unwrap();
    assert!(validate_rel_symlink(&dest2.join("b"), &dest2, Path::new("a/up/file")).is_err());

    // 3. Legitimate shared-library symlink chain inside `lib/` must still succeed.
    let dest3 = tmp.path().join("dest_ok");
    fs::create_dir_all(&dest3).unwrap();
    let mut tar_ok = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut tar_ok);
        let payload = b"so-bytes";
        let mut f = tar::Header::new_gnu();
        f.set_entry_type(tar::EntryType::Regular);
        f.set_size(payload.len() as u64);
        f.set_mode(0o755);
        f.set_cksum();
        builder
            .append_data(&mut f, "lib/liba.so.1.0", &payload[..])
            .unwrap();

        let mut l1 = tar::Header::new_gnu();
        l1.set_entry_type(tar::EntryType::Symlink);
        l1.set_size(0);
        l1.set_mode(0o777);
        builder
            .append_link(&mut l1, "lib/liba.so.1", "liba.so.1.0")
            .unwrap();

        let mut l2 = tar::Header::new_gnu();
        l2.set_entry_type(tar::EntryType::Symlink);
        l2.set_size(0);
        l2.set_mode(0o777);
        builder
            .append_link(&mut l2, "lib/liba.so", "liba.so.1")
            .unwrap();
        builder.finish().unwrap();
    }
    extract_tar_reader_safely(io::Cursor::new(tar_ok), &dest3).unwrap();
    assert_eq!(fs::read(dest3.join("lib/liba.so")).unwrap(), b"so-bytes");
}
