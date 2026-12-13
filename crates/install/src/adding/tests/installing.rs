use super::*;

#[tokio::test]
async fn a_project_plans_its_newest_fitting_file() {
    let Search {
        installer,
        modrinth,
        _site,
        _root,
    } = mods_to_search("manage-plan-newest").await;

    let plan = installer
        .adding()
        .content_plan_newest(&modrinth, "sodium", ReleaseLevel::Release)
        .await
        .unwrap();
    assert_eq!(plan.file.id, "sodium-v2", "the newest file is planned");
    assert_eq!(plan.project.id, "sodium");
    let betas_only = installer
        .adding()
        .content_plan_newest(&modrinth, "prickle", ReleaseLevel::Release)
        .await
        .unwrap();
    assert_eq!(
        betas_only.file.id, "prickle-v1",
        "a project without a file at the level still installs its newest"
    );
    let unfit = installer
        .adding()
        .content_plan_newest(&modrinth, "nofile", ReleaseLevel::Release)
        .await;
    assert!(matches!(unfit, Err(InstallError::ContentUnfit(name)) if name == "Project nofile"));
    let missing = installer
        .adding()
        .content_plan_newest(&modrinth, "none", ReleaseLevel::Release)
        .await;
    assert!(matches!(
        missing,
        Err(InstallError::ContentNotFound(ProjectSource::Modrinth))
    ));
}

#[tokio::test]
async fn an_update_brings_the_required_dependency_that_is_missing() {
    let Search {
        installer,
        modrinth,
        _site,
        _root,
    } = mods_to_search("manage-update-dependency").await;

    let updated = installer
        .adding()
        .content_update(&modrinth, "sodium-v2")
        .await
        .unwrap();
    assert_eq!(
        updated.installed,
        ["mods/sodium-2.jar", "mods/prickle.jar"],
        "the required dependency that is missing comes along; the present one and the optional one do not"
    );
    assert!(updated.skipped.is_empty());
}

#[tokio::test]
async fn a_plan_tells_what_is_present_what_installs_and_what_cannot() {
    let Adding {
        installer,
        modrinth,
        _site,
        _root,
        ..
    } = mods_to_add("manage-add-plan").await;

    let plan = installer
        .adding()
        .content_plan(&modrinth, "sodium-v1", None)
        .await
        .unwrap();

    assert_eq!(plan.folder, PackFolder::Mods);
    assert_eq!(plan.replaces, None);
    let states: Vec<(String, bool, String)> = plan
        .dependencies
        .iter()
        .map(|dependency| {
            let state = match &dependency.state {
                DependencyState::Install { file } => format!("install {}", file.id),
                DependencyState::Present { path } => format!("present {path}"),
                DependencyState::Manual { file_name, .. } => format!("manual {file_name}"),
                DependencyState::Unfit => "unfit".to_owned(),
            };
            (dependency.project_id.clone(), dependency.required, state)
        })
        .collect();
    let expected = [
        ("lithium", true, "install lithium-v1"),
        ("iris", false, "install iris-v1"),
        ("create-m", true, "present mods/create.jar"),
        ("blocked", true, "manual blocked.jar"),
        ("unfit", true, "unfit"),
        ("nowhere", true, "unfit"),
    ];
    let expected: Vec<(String, bool, String)> = expected
        .iter()
        .map(|(id, required, state)| (id.to_string(), *required, state.to_string()))
        .collect();
    assert_eq!(states, expected);
    assert!(plan.dependencies[2].project.is_some());
    assert!(plan.dependencies[5].project.is_none());
    let iris = &plan.dependencies[1];
    assert!(
        !iris.required,
        "iris is wanted by lithium, which brings it as optional for sodium"
    );
    let unfit = installer
        .adding()
        .content_plan(&modrinth, "pack-v1", None)
        .await;
    assert!(matches!(unfit, Err(InstallError::ContentUnfit(name)) if name == "Project a-modpack"));
    let missing = installer
        .adding()
        .content_plan(&modrinth, "none", None)
        .await;
    assert!(matches!(
        missing,
        Err(InstallError::ContentNotFound(ProjectSource::Modrinth))
    ));
}

#[tokio::test]
async fn an_install_brings_the_chosen_dependencies_and_their_records() {
    let Adding {
        installer,
        modrinth,
        instance,
        _site,
        _root,
    } = mods_to_add("manage-add").await;

    let installed = sodium_with_lithium(&installer, &modrinth).await;

    assert_eq!(installed.installed, ["mods/sodium.jar", "mods/lithium.jar"]);
    assert!(installed.skipped.is_empty());
    assert!(!instance.join(CONTENT_STAGING_DIR).exists());
    let downloaded: Vec<_> = installer
        .shared
        .history
        .entries()
        .await
        .unwrap()
        .into_iter()
        .filter(|entry| entry.item.kind == crate::history::DownloadKind::Mod)
        .map(|entry| (entry.item.name, entry.item.file, entry.item.action))
        .collect();
    assert_eq!(
        downloaded,
        [
            (
                "Project sodium".to_owned(),
                "sodium.jar".to_owned(),
                DownloadAction::Install
            ),
            (
                "Project lithium".to_owned(),
                "lithium.jar".to_owned(),
                DownloadAction::Install
            ),
        ]
    );
    let added = added_record(&instance).await;
    assert_eq!(added.files.len(), 2);
    assert_eq!(added.files[0].path, "mods/sodium.jar");
    assert_eq!(added.files[0].dependencies.len(), 6);
    assert_eq!(added.files[1].path, "mods/lithium.jar");
    assert_eq!(
        added.files[1].source,
        AddedSource::Modrinth {
            project_id: "lithium".into(),
            version_id: "lithium-v1".into()
        }
    );
    let listed = paths_and_origins(&installer).await;
    assert!(listed.contains(&("mods/sodium.jar".into(), true, "added".into())));
    assert!(listed.contains(&("mods/lithium.jar".into(), true, "added".into())));
    assert!(!listed.iter().any(|(path, _, _)| path == "mods/iris.jar"));
    let edges = installer
        .shared
        .cache
        .lookup_dependencies(ProjectSource::Modrinth, "sodium-v1")
        .await;
    assert_eq!(edges.len(), 6);
    let cached = installer
        .shared
        .cache
        .lookup(vec![ProjectKey {
            source: ProjectSource::Modrinth,
            id: "lithium".into(),
        }])
        .await;
    assert_eq!(cached.len(), 1);
}

#[tokio::test]
async fn a_plan_for_a_file_that_is_installed_says_what_it_replaces() {
    let Adding {
        installer,
        modrinth,
        _site,
        _root,
        ..
    } = mods_to_add("manage-add-again").await;
    sodium_with_lithium(&installer, &modrinth).await;

    let again = installer
        .adding()
        .content_plan(&modrinth, "sodium-v1", None)
        .await
        .unwrap();
    assert_eq!(again.replaces.as_deref(), Some("mods/sodium.jar"));
    assert!(matches!(
        &again.dependencies[0].state,
        DependencyState::Present { path } if path == "mods/lithium.jar"
    ));
}

#[tokio::test]
async fn a_file_the_instance_holds_under_another_name_is_left_out_and_is_no_download() {
    let Adding {
        installer,
        modrinth,
        instance,
        _site,
        _root,
    } = mods_to_add("manage-add-twin").await;
    sodium_with_lithium(&installer, &modrinth).await;

    let installed = installer
        .adding()
        .content_install(&modrinth, "twin-v1", None, &[])
        .await
        .unwrap();
    assert!(installed.installed.is_empty());
    assert_eq!(installed.skipped, ["twin.jar"]);
    assert!(!instance.join("mods/twin.jar").exists());
    assert_eq!(added_record(&instance).await.files.len(), 2);
    let downloaded = installer.shared.history.entries().await.unwrap();
    assert!(
        !downloaded.iter().any(|entry| entry.item.file == "twin.jar"),
        "a file that was left out is no download"
    );
}

#[tokio::test]
async fn a_file_nobody_serves_is_refused_with_its_name_and_page() {
    let Adding {
        installer,
        modrinth,
        _site,
        _root,
        ..
    } = mods_to_add("manage-add-blocked").await;

    let refused = installer
        .adding()
        .content_install(&modrinth, "blocked-v1", None, &[])
        .await;
    assert!(matches!(
        refused,
        Err(InstallError::ContentManual { name, page_url }) if name == "blocked.jar" && page_url.ends_with("/blocked-v1")
    ));
}

#[tokio::test]
async fn dependencies_a_project_lists_next_to_itself_are_read_in_one_request() {
    let InstallerSetup {
        installer,
        site,
        root: _root,
        ..
    } = installer("manage-add-listed").await;
    let source = pack(&site);
    installer.modpack().install(&source).await.unwrap();
    let curseforge = FakeContent::new(ProjectSource::Curseforge)
        .project("1", "sodium", ContentKind::Mod)
        .project("2", "lithium", ContentKind::Mod)
        .project("3", "iris", ContentKind::Mod)
        .project("4", "architectury", ContentKind::Mod)
        .project("5", "unlisted", ContentKind::Mod)
        .project("6", "flywheel", ContentKind::Mod)
        .project("7", "jade", ContentKind::Mod)
        .project("1011", "create", ContentKind::Mod)
        .latest("2", "19", Some(ContentLoader::Neoforge))
        .latest("2", "20", Some(ContentLoader::Neoforge))
        .latest("3", "30", Some(ContentLoader::Neoforge))
        .latest("4", "40", Some(ContentLoader::Fabric))
        .latest("6", "60", Some(ContentLoader::Neoforge))
        .latest("7", "70", Some(ContentLoader::Neoforge))
        .latest("1011", "99", Some(ContentLoader::Neoforge))
        .file(
            &site,
            "1",
            "10",
            "sodium.jar",
            Some(&jar("sodium")),
            &[
                ("2", true),
                ("3", false),
                ("4", true),
                ("5", true),
                ("7", true),
                ("1011", true),
            ],
        )
        .file(
            &site,
            "2",
            "20",
            "lithium.jar",
            Some(&jar("lithium")),
            &[("3", true)],
        )
        .file(
            &site,
            "2",
            "19",
            "lithium-old.jar",
            Some(&jar("lithium-old")),
            &[],
        )
        .file(&site, "3", "30", "iris.jar", Some(&jar("iris")), &[])
        .file(
            &site,
            "4",
            "41",
            "architectury.jar",
            Some(&jar("architectury")),
            &[("6", true)],
        )
        .file(
            &site,
            "5",
            "50",
            "unlisted.jar",
            Some(&jar("unlisted")),
            &[],
        )
        .file(
            &site,
            "6",
            "60",
            "flywheel.jar",
            Some(&jar("flywheel")),
            &[],
        )
        .file(&site, "7", "71", "jade.jar", Some(&jar("jade")), &[]);

    let plan = installer
        .adding()
        .content_plan(&curseforge, "10", None)
        .await
        .unwrap();

    let planned = |project_id: &str| {
        plan.dependencies
            .iter()
            .find(|dependency| dependency.project_id == project_id)
            .and_then(|dependency| match &dependency.state {
                DependencyState::Install { file } => Some(file.id.clone()),
                _ => None,
            })
    };
    assert_eq!(
        planned("2").as_deref(),
        Some("20"),
        "the newest listed file is taken"
    );
    assert_eq!(planned("3").as_deref(), Some("30"));
    assert_eq!(
        planned("4").as_deref(),
        Some("41"),
        "a project listing nothing for the loader is asked for its files"
    );
    assert_eq!(planned("5").as_deref(), Some("50"));
    assert_eq!(planned("6").as_deref(), Some("60"));
    assert_eq!(
        planned("7").as_deref(),
        Some("71"),
        "a project whose listed file the batch does not return is asked for its files"
    );
    let present = plan
        .dependencies
        .iter()
        .find(|dependency| dependency.project_id == "1011")
        .map(|dependency| matches!(dependency.state, DependencyState::Present { .. }));
    assert_eq!(present, Some(true));
    assert_eq!(
        curseforge.asked(),
        [
            "file 10",
            r#"projects ["1"]"#,
            r#"projects ["2", "3", "4", "5", "7", "1011"]"#,
            r#"files by id ["20", "30", "70"]"#,
            "files 4",
            "files 5",
            "files 7",
            r#"projects ["6"]"#,
            r#"files by id ["60"]"#,
        ],
        "the listed files of a level are read at once, a present one never, the rest one project at a time"
    );
}

#[tokio::test]
async fn a_switched_off_jar_does_not_hide_a_chosen_dependency() {
    let InstallerSetup {
        installer,
        site,
        root,
        ..
    } = installer("manage-add-off").await;
    let source = pack(&site);
    installer.modpack().install(&source).await.unwrap();
    let instance = root.join("instances/dev");
    std::fs::write(
        instance.join("mods/lithium-by-hand.jar.disabled"),
        jar("lithium"),
    )
    .unwrap();
    let modrinth = FakeContent::new(ProjectSource::Modrinth)
        .project("sodium", "sodium", ContentKind::Mod)
        .project("lithium", "lithium", ContentKind::Mod)
        .file(
            &site,
            "sodium",
            "sodium-v1",
            "sodium.jar",
            Some(&jar("sodium")),
            &[("lithium", true)],
        )
        .file(
            &site,
            "lithium",
            "lithium-v1",
            "lithium.jar",
            Some(&jar("lithium")),
            &[],
        );

    let plan = installer
        .adding()
        .content_plan(&modrinth, "sodium-v1", None)
        .await
        .unwrap();
    assert!(matches!(
        &plan.dependencies[0].state,
        DependencyState::Install { file } if file.id == "lithium-v1"
    ));

    let installed = installer
        .adding()
        .content_install(&modrinth, "sodium-v1", None, &["lithium".to_owned()])
        .await
        .unwrap();
    assert_eq!(installed.installed, ["mods/sodium.jar", "mods/lithium.jar"]);
    assert!(installed.skipped.is_empty());
    assert!(instance.join("mods/lithium.jar").exists());
    assert!(instance.join("mods/lithium-by-hand.jar.disabled").exists());
}

#[tokio::test]
async fn a_file_no_source_serves_is_looked_for_on_the_other_site_by_its_hash() {
    let InstallerSetup {
        installer,
        site,
        root,
        ..
    } = installer("manage-elsewhere").await;
    let source = pack(&site);
    installer.modpack().install(&source).await.unwrap();
    let instance = root.join("instances/dev");
    let curseforge = FakeContent::new(ProjectSource::Curseforge)
        .project("11", "culling", ContentKind::Mod)
        .project("12", "served", ContentKind::Mod)
        .file(&site, "11", "1101", "culling.jar", None, &[])
        .file(&site, "12", "1202", "served-2.jar", None, &[])
        .file(
            &site,
            "12",
            "1201",
            "served-1.jar",
            Some(&jar("served")),
            &[],
        );
    let modrinth = FakeContent::new(ProjectSource::Modrinth)
        .project("culling-m", "culling", ContentKind::Mod)
        .file(
            &site,
            "culling-m",
            "culling-m-v1",
            "culling-m.jar",
            Some(b"unserved"),
            &[],
        );

    let mut blocked = installer
        .adding()
        .content_plan(&curseforge, "1101", None)
        .await
        .unwrap();
    assert_eq!(blocked.file.download.url, None);
    assert_eq!(blocked.elsewhere, None);

    let mut same_site = blocked.clone();
    same_site.look_elsewhere(&curseforge).await;
    assert_eq!(same_site.elsewhere, None);
    assert!(
        !curseforge
            .asked()
            .iter()
            .any(|asked| asked.starts_with("identify")),
        "a site is not asked about its own file"
    );

    let mut unanswered = blocked.clone();
    unanswered
        .look_elsewhere(&FakeContent::new(ProjectSource::Modrinth).down())
        .await;
    assert_eq!(unanswered.elsewhere, None);

    let mut unknown = blocked.clone();
    unknown
        .look_elsewhere(&FakeContent::new(ProjectSource::Modrinth))
        .await;
    assert_eq!(unknown.elsewhere, None);

    blocked.look_elsewhere(&modrinth).await;
    let twin = blocked.elsewhere.expect("the same file on Modrinth");
    assert_eq!(twin.id, "culling-m-v1");
    assert_eq!(twin.source, ProjectSource::Modrinth);
    assert_eq!(twin.sha1, blocked.file.sha1);
    assert_eq!(modrinth.asked(), ["identify 1"]);

    let mut served = installer
        .adding()
        .content_plan(&curseforge, "1201", None)
        .await
        .unwrap();
    served.look_elsewhere(&modrinth).await;
    assert_eq!(served.elsewhere, None);

    installer
        .adding()
        .content_install(&curseforge, "1201", None, &[])
        .await
        .unwrap();
    let mut update = installer
        .adding()
        .content_plan(&curseforge, "1202", None)
        .await
        .unwrap();
    assert_eq!(update.replaces.as_deref(), Some("mods/served-1.jar"));
    update.look_elsewhere(&modrinth).await;
    assert_eq!(update.elsewhere, None);
    assert_eq!(
        modrinth.asked(),
        ["identify 1"],
        "only a file nothing serves and nothing is replaced by is asked about"
    );

    let installed = installer
        .adding()
        .content_install(&modrinth, &twin.id, Some(&twin.sha1), &[])
        .await
        .unwrap();
    assert_eq!(installed.installed, ["mods/culling-m.jar"]);
    assert_eq!(
        std::fs::read(instance.join("mods/culling-m.jar")).unwrap(),
        b"unserved"
    );

    let folder = installer
        .manage()
        .content_folder(PackFolder::Shaderpacks)
        .await
        .unwrap();
    assert_eq!(folder, instance.join("shaderpacks"));
    assert!(folder.is_dir());
}

#[tokio::test]
async fn a_file_offered_as_the_same_is_installed_as_the_one_that_carries_the_hash() {
    let InstallerSetup {
        installer,
        site,
        root,
        ..
    } = installer("manage-elsewhere-second").await;
    let source = pack(&site);
    installer.modpack().install(&source).await.unwrap();
    let instance = root.join("instances/dev");
    let curseforge = FakeContent::new(ProjectSource::Curseforge)
        .project("11", "culling", ContentKind::Mod)
        .file(&site, "11", "1101", "culling.jar", None, &[]);
    let modrinth = FakeContent::new(ProjectSource::Modrinth)
        .project("culling-m", "culling", ContentKind::Mod)
        .file(
            &site,
            "culling-m",
            "culling-m-v1",
            "culling-first.jar",
            Some(b"another file"),
            &[],
        )
        .file(
            &site,
            "culling-m",
            "culling-m-v1",
            "culling-m.jar",
            Some(b"unserved"),
            &[],
        );

    let mut blocked = installer
        .adding()
        .content_plan(&curseforge, "1101", None)
        .await
        .unwrap();
    blocked.look_elsewhere(&modrinth).await;
    let twin = blocked.elsewhere.expect("the same file on Modrinth");
    assert_eq!(twin.file_name, "culling-m.jar");
    assert_eq!(twin.sha1, blocked.file.sha1);

    let by_id_alone = installer
        .adding()
        .content_plan(&modrinth, &twin.id, None)
        .await
        .unwrap();
    assert_eq!(
        by_id_alone.file.file_name, "culling-first.jar",
        "the ID alone names the first file of the two"
    );
    let planned = installer
        .adding()
        .content_plan(&modrinth, &twin.id, Some(&twin.sha1))
        .await
        .unwrap();
    assert_eq!(planned.file, twin);

    let other = Sha1::of(b"a file the site does not hold").to_string();
    let refused = installer
        .adding()
        .content_install(&modrinth, &twin.id, Some(&other), &[])
        .await;
    assert!(matches!(
        refused,
        Err(InstallError::ContentNotAsOffered(ProjectSource::Modrinth))
    ));
    assert!(!instance.join("mods/culling-first.jar").exists());
    let unknown = installer
        .adding()
        .content_plan(&modrinth, "none", Some(&twin.sha1))
        .await;
    assert!(matches!(
        unknown,
        Err(InstallError::ContentNotFound(ProjectSource::Modrinth))
    ));

    let installed = installer
        .adding()
        .content_install(&modrinth, &twin.id, Some(&twin.sha1), &[])
        .await
        .unwrap();
    assert_eq!(installed.installed, ["mods/culling-m.jar"]);
    assert_eq!(
        std::fs::read(instance.join("mods/culling-m.jar")).unwrap(),
        b"unserved"
    );
    assert!(!instance.join("mods/culling-first.jar").exists());
}

#[tokio::test]
async fn a_shown_plan_installs_what_it_named_and_nothing_a_site_names_since() {
    let InstallerSetup {
        installer,
        site,
        root,
        ..
    } = installer("manage-add-as-shown").await;
    let source = pack(&site);
    installer.modpack().install(&source).await.unwrap();
    let instance = root.join("instances/dev");
    let sodium = |content: FakeContent| {
        content
            .project("sodium", "sodium", ContentKind::Mod)
            .project("lithium", "lithium", ContentKind::Mod)
            .file(
                &site,
                "sodium",
                "sodium-v1",
                "sodium.jar",
                Some(&jar("sodium")),
                &[("lithium", true)],
            )
    };
    let modrinth = sodium(FakeContent::new(ProjectSource::Modrinth)).file(
        &site,
        "lithium",
        "lithium-v1",
        "lithium.jar",
        Some(&jar("lithium")),
        &[],
    );
    let since = sodium(FakeContent::new(ProjectSource::Modrinth)).file(
        &site,
        "lithium",
        "lithium-v2",
        "lithium-2.jar",
        Some(&jar("lithium")),
        &[],
    );
    let chosen = ["lithium".to_owned()];
    let shown = installer
        .adding()
        .content_plan(&modrinth, "sodium-v1", None)
        .await
        .unwrap();
    let named: Vec<&str> = shown
        .files_with(&chosen)
        .iter()
        .map(|file| file.id.as_str())
        .collect();
    assert_eq!(named, ["sodium-v1", "lithium-v1"]);
    assert_eq!(shown.files_with(&[]).len(), 1);

    let changed = installer
        .adding()
        .content_install_as_shown(&since, &shown, &chosen)
        .await;
    assert!(matches!(changed, Err(InstallError::ContentPlanChanged)));
    assert!(!instance.join("mods/sodium.jar").exists());
    assert!(!instance.join("mods/lithium-2.jar").exists());

    installer
        .adding()
        .content_install(&modrinth, "lithium-v1", None, &[])
        .await
        .unwrap();
    let installed = installer
        .adding()
        .content_install_as_shown(&since, &shown, &chosen)
        .await
        .unwrap();
    assert_eq!(
        installed.installed,
        ["mods/sodium.jar"],
        "a dependency that got in since is no change: less is installed than was shown"
    );
}

#[tokio::test]
async fn a_shown_plan_is_installed_as_it_was_shown() {
    let Search {
        installer,
        modrinth,
        _site,
        _root,
    } = mods_to_search("manage-add-as-shown-same").await;
    let shown = installer
        .adding()
        .content_plan(&modrinth, "sodium-v2", None)
        .await
        .unwrap();
    let chosen = ["prickle".to_owned()];
    assert!(!installer.adding().is_in_place(&shown).await);

    let installed = installer
        .adding()
        .content_install_as_shown(&modrinth, &shown, &chosen)
        .await
        .unwrap();
    assert_eq!(
        installed.installed,
        ["mods/sodium-2.jar", "mods/prickle.jar"]
    );

    let held = installer
        .adding()
        .content_plan(&modrinth, "sodium-v2", None)
        .await
        .unwrap();
    assert_eq!(held.replaces.as_deref(), Some("mods/sodium-2.jar"));
    assert!(installer.adding().is_in_place(&held).await);

    let again = installer
        .adding()
        .content_install_as_shown(&modrinth, &shown, &chosen)
        .await;
    assert!(
        matches!(again, Err(InstallError::ContentPlanChanged)),
        "it would now take the place of the file it installed: {again:?}"
    );
}
