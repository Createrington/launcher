use super::*;

#[tokio::test]
async fn fabric_and_quilt_versions_are_listed_from_their_meta_servers() {
    let InstallersSetup {
        installers,
        site,
        root: _root,
        ..
    } = installers("installer-fabric-versions").await;
    publish_versions(
        &site,
        &[
            version(&site, "1.21.1", ASSETS),
            version(&site, "1.19", &[]),
            version(&site, "1.18.2", &[]),
        ],
    );
    site.page(
        "/meta/versions/intermediary/1.21.1",
        serde_json::to_vec(&json!([{"version": "1.21.1"}])).unwrap(),
    );
    site.page(
        "/quilt-meta/versions/intermediary/1.21.1",
        serde_json::to_vec(&json!([{"version": "1.21.1"}])).unwrap(),
    );
    site.page(
        "/meta/versions/loader",
        serde_json::to_vec(&json!([
            {"version": "0.20.0", "stable": false},
            {"version": "0.19.5", "stable": true},
        ]))
        .unwrap(),
    );

    let listed = installers
        .loader_versions(LoaderKind::Fabric, "1.21.1")
        .await
        .unwrap();

    assert_eq!(
        listed,
        [
            LoaderVersion {
                version: "0.19.5".into(),
                stable: true
            },
            LoaderVersion {
                version: "0.20.0".into(),
                stable: false
            },
        ]
    );
    site.page(
        "/quilt-meta/versions/loader",
        serde_json::to_vec(&json!([
            {"version": "0.30.2-beta.1"},
            {"version": "0.29.2"},
        ]))
        .unwrap(),
    );
    let listed = installers
        .loader_versions(LoaderKind::Quilt, "1.21.1")
        .await
        .unwrap();
    let names: Vec<_> = listed
        .iter()
        .map(|loader| (loader.version.as_str(), loader.stable))
        .collect();
    assert_eq!(names, [("0.29.2", true), ("0.30.2-beta.1", false)]);
    assert!(installers
        .loader_versions(LoaderKind::Quilt, "1.19")
        .await
        .unwrap()
        .is_empty());
    assert!(matches!(
        installers.loader_versions(LoaderKind::Quilt, "9.9.9").await,
        Err(InstallError::UnknownVersion(id)) if id == "9.9.9"
    ));
    assert!(matches!(
        installers.loader_versions(LoaderKind::Quilt, "1.18.2").await,
        Err(InstallError::UnsupportedVersion(id)) if id == "1.18.2"
    ));
}

#[tokio::test]
async fn neoforge_and_forge_versions_are_listed_from_their_mavens_for_the_minecraft_version() {
    let InstallersSetup {
        installers,
        site,
        root: _root,
        ..
    } = installers("installer-maven-versions").await;
    publish_versions(
        &site,
        &[
            version(&site, "1.21.1", ASSETS),
            version(&site, "1.20.1", &[]),
            version(&site, "1.19.4", &[]),
            version(&site, "1.19", &[]),
            version(&site, "1.18.2", &[]),
        ],
    );
    site.page(
        "/maven/net/neoforged/neoforge/maven-metadata.xml",
        b"<metadata><versioning><versions><version>21.1.0-beta</version><version>21.1.9</version><version>21.10.64</version><version>26.3.0.94</version><version>21.1.10</version></versions></versioning></metadata>",
    );
    site.page(
        "/maven/net/minecraftforge/forge/maven-metadata.xml",
        b"<metadata><versioning><versions><version>1.18.2-40.2.0</version><version>1.21.1-52.1.2</version><version>1.21.10-60.1.18</version><version>1.21.1-52.1.20</version></versions></versioning></metadata>",
    );
    site.page(
        "/maven/net/neoforged/forge/maven-metadata.xml",
        b"<metadata><versioning><versions><version>1.20.1-47.1.5</version><version>1.20.1-47.1.106</version></versions></versioning></metadata>",
    );

    let neoforge = installers
        .loader_versions(LoaderKind::NeoForge, "1.21.1")
        .await
        .unwrap();
    let forge = installers
        .loader_versions(LoaderKind::Forge, "1.21.1")
        .await
        .unwrap();

    let names = |listed: &[LoaderVersion]| -> Vec<(String, bool)> {
        listed
            .iter()
            .map(|loader| (loader.version.clone(), loader.stable))
            .collect()
    };
    assert_eq!(
        names(&neoforge),
        [
            ("21.1.10".to_owned(), true),
            ("21.1.9".to_owned(), true),
            ("21.1.0-beta".to_owned(), false),
        ]
    );
    assert_eq!(
        names(&forge),
        [("52.1.20".to_owned(), true), ("52.1.2".to_owned(), true)]
    );
    let first_line = installers
        .loader_versions(LoaderKind::NeoForge, "1.20.1")
        .await
        .unwrap();
    assert_eq!(
        names(&first_line),
        [("47.1.106".to_owned(), true), ("47.1.5".to_owned(), true)]
    );
    assert!(installers
        .loader_versions(LoaderKind::NeoForge, "1.19.4")
        .await
        .unwrap()
        .is_empty());
    // Forge publishes for 1.18.2, which the launcher makes no instance for: every loader answers the same.
    for loader in [LoaderKind::Forge, LoaderKind::NeoForge] {
        assert!(matches!(
            installers.loader_versions(loader, "1.18.2").await,
            Err(InstallError::UnsupportedVersion(id)) if id == "1.18.2"
        ));
    }
}

#[tokio::test]
async fn minecraft_versions_are_read_once_and_a_custom_instance_is_made_for_one_of_them() {
    let InstallersSetup {
        installers,
        site,
        root,
        ..
    } = installers("installer-versions").await;
    publish_versions(
        &site,
        &[
            version(&site, "1.21.1", ASSETS),
            version(&site, "1.19", &[]),
            version(&site, "1.18.2", &[]),
        ],
    );
    let manifests = || {
        site.targets()
            .iter()
            .filter(|page| page.as_str() == "/version_manifest_v2.json")
            .count()
    };

    assert_eq!(
        installers.minecraft_versions().await.unwrap(),
        ["1.21.1", "1.19"]
    );
    assert_eq!(
        installers.minecraft_versions().await.unwrap(),
        ["1.21.1", "1.19"]
    );
    assert_eq!(manifests(), 1, "the list is kept for the session");

    assert!(matches!(
        installers.create_custom("Old", "1.18.2", None).await,
        Err(InstallError::UnsupportedVersion(id)) if id == "1.18.2"
    ));
    assert!(matches!(
        installers.create_custom("Typo", "1.21.1.1", None).await,
        Err(InstallError::UnknownVersion(id)) if id == "1.21.1.1"
    ));
    assert!(matches!(
        installers
            .create_custom("LiteLoader", "1.21.1", Some("liteloader-1.12.2"))
            .await,
        Err(InstallError::UnsupportedLoader(_))
    ));
    assert!(std::fs::read_dir(root.join("instances"))
        .map(|folders| folders.count() == 0)
        .unwrap_or(true));

    let made = installers
        .create_custom("Vanilla", "1.21.1", None)
        .await
        .unwrap();
    assert_eq!(
        made.origin,
        Origin::Custom {
            minecraft_version: "1.21.1".into(),
            loader: None,
        }
    );
    assert_eq!(manifests(), 1);
}
