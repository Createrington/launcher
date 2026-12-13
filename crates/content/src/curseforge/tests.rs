use std::sync::Mutex;

use launcher_api::{
    ContentDownload, ContentFileBatch, ContentFilters, ContentFingerprints, ContentKind,
    ContentLinks, ContentLoader, ContentProjectDetails, ContentProjects, FingerprintMatch,
    LatestFile, PackFileSource, Pagination, ReleaseType,
};

use super::*;
use crate::Changelogs;

#[derive(Default)]
struct FakeApp {
    projects: Vec<Project>,
    files: Vec<ContentFile>,
    refusal: Option<(u16, Option<ErrorCode>)>,
    no_session: bool,
    asked: Mutex<Vec<String>>,
    meeting: Option<tokio::sync::Barrier>,
}

impl FakeApp {
    fn refuse(&self) -> Result<(), ApiError> {
        if self.no_session {
            return Err(ApiError::NoSession);
        }
        match self.refusal {
            Some((status, code)) => Err(ApiError::Refused {
                status,
                code,
                message: "no".into(),
                retry_after: None,
            }),
            None => Ok(()),
        }
    }
}

impl AppContent for FakeApp {
    async fn search_content(&self, query: &ContentQuery) -> Result<ContentSearch, ApiError> {
        self.refuse()?;
        let target = match (&query.target.minecraft_version, &query.target.loader) {
            (None, None) => String::new(),
            (version, loader) => format!(
                " for {} on {}",
                version.as_deref().unwrap_or("any version"),
                loader.as_ref().map_or("any loader", ContentLoader::name)
            ),
        };
        self.asked.lock().unwrap().push(format!(
            "search {} {} limit {}{target}",
            query.text,
            query.kind.name(),
            query.page.limit
        ));
        Ok(ContentSearch {
            projects: Vec::new(),
            pagination: Pagination {
                page: 0,
                limit: 20,
                total: 0,
                total_pages: 0,
            },
        })
    }

    async fn content_projects(&self, project_ids: &[u64]) -> Result<ContentProjects, ApiError> {
        self.refuse()?;
        self.asked
            .lock()
            .unwrap()
            .push(format!("projects {project_ids:?}"));
        let projects = project_ids
            .iter()
            .filter_map(|id| {
                self.projects
                    .iter()
                    .find(|project| project.id == id.to_string())
                    .cloned()
            })
            .collect();
        Ok(ContentProjects { projects })
    }

    async fn content_files(
        &self,
        project_id: u64,
        target: &ContentTarget,
        page: ContentPage,
    ) -> Result<ContentFiles, ApiError> {
        self.refuse()?;
        let loader = target
            .loader
            .as_ref()
            .map(|loader| format!(" on {}", loader.name()))
            .unwrap_or_default();
        self.asked.lock().unwrap().push(format!(
            "files {project_id} page {} limit {}{loader}",
            page.page, page.limit
        ));
        let files: Vec<ContentFile> = self
            .files
            .iter()
            .filter(|file| file.project_id == project_id.to_string())
            .filter(|file| {
                target
                    .loader
                    .as_ref()
                    .is_none_or(|loader| file.loaders.contains(loader))
            })
            .cloned()
            .collect();
        let total = files.len() as u32;
        Ok(ContentFiles {
            files,
            pagination: Pagination {
                page: page.page,
                limit: page.limit,
                total,
                total_pages: total.min(1),
            },
        })
    }

    async fn content_file(&self, file_id: u64) -> Result<ContentFile, ApiError> {
        self.refuse()?;
        self.asked.lock().unwrap().push(format!("file {file_id}"));
        if let Some(meeting) = &self.meeting {
            meeting.wait().await;
        }
        self.files
            .iter()
            .find(|file| file.id == file_id.to_string())
            .cloned()
            .ok_or(ApiError::Refused {
                status: 404,
                code: Some(ErrorCode::FileNotFound),
                message: "no such file".into(),
                retry_after: None,
            })
    }

    async fn content_files_by_id(&self, file_ids: &[u64]) -> Result<ContentFileBatch, ApiError> {
        self.refuse()?;
        self.asked
            .lock()
            .unwrap()
            .push(format!("files by id {file_ids:?}"));
        let mut batch = ContentFileBatch::default();
        for id in file_ids {
            if let Some(file) = self.files.iter().find(|file| file.id == id.to_string()) {
                batch.files.push(file.clone());
            }
        }
        Ok(batch)
    }

    async fn content_project(&self, project_id: u64) -> Result<ContentProjectDetails, ApiError> {
        self.refuse()?;
        self.asked
            .lock()
            .unwrap()
            .push(format!("project {project_id}"));
        let project = self
            .projects
            .iter()
            .find(|project| project.id == project_id.to_string())
            .cloned()
            .ok_or(ApiError::Refused {
                status: 404,
                code: Some(ErrorCode::ProjectNotFound),
                message: "no such project".into(),
                retry_after: None,
            })?;
        Ok(ContentProjectDetails {
            project,
            description: Some(" ".into()),
            downloads: Some(42),
            categories: vec!["Technology".into()],
            links: ContentLinks {
                source: Some("https://github.com/x/y".into()),
                issues: None,
                wiki: None,
            },
            created_at: Some("2019-01-01T00:00:00.000Z".into()),
            updated_at: Some("2026-09-01T10:00:00.000Z".into()),
            gallery: vec!["https://media.forgecdn.net/attachments/1.png".into()],
        })
    }

    async fn content_changelog(
        &self,
        project_id: u64,
        file_id: u64,
    ) -> Result<Option<String>, ApiError> {
        self.refuse()?;
        self.asked
            .lock()
            .unwrap()
            .push(format!("changelog {project_id} {file_id}"));
        Ok((file_id == 6641610).then(|| "<p>Fixed</p>".to_owned()))
    }

    async fn identify_fingerprints(
        &self,
        fingerprints: &[u32],
    ) -> Result<ContentFingerprints, ApiError> {
        self.refuse()?;
        self.asked
            .lock()
            .unwrap()
            .push(format!("fingerprints {fingerprints:?}"));
        let matches = fingerprints
            .iter()
            .filter(|fingerprint| matches!(**fingerprint, 77 | 78))
            .flat_map(|fingerprint| {
                [
                    ("other", "0000"),
                    ("6641610", "A9993E364706816ABA3E25717850C26C9CD0D89D"),
                ]
                .map(|(id, sha1)| (*fingerprint, id, sha1))
            })
            .map(|(fingerprint, id, sha1)| FingerprintMatch {
                fingerprint,
                project: project("328085"),
                file: ContentFile {
                    source: ProjectSource::Curseforge,
                    project_id: "328085".into(),
                    id: id.into(),
                    file_name: format!("create-{id}.jar"),
                    size: 1,
                    sha1: sha1.into(),
                    page_url: "https://www.curseforge.com/minecraft/mc-mods/create/files/6641610"
                        .into(),
                    download: ContentDownload {
                        served_by: PackFileSource::Curseforge,
                        url: None,
                    },
                    display_name: "Create 6.0.6".into(),
                    version: None,
                    release_type: ReleaseType::Release,
                    published_at: None,
                    game_versions: Vec::new(),
                    loaders: Vec::new(),
                    dependencies: Vec::new(),
                    downloads: None,
                    changelog: None,
                },
            })
            .collect();
        Ok(ContentFingerprints { matches })
    }

    async fn content_categories(
        &self,
        kind: &ContentKind,
    ) -> Result<Vec<ContentCategory>, ApiError> {
        self.refuse()?;
        self.asked
            .lock()
            .unwrap()
            .push(format!("categories {}", kind.name()));
        Ok(vec![ContentCategory {
            id: "412".into(),
            name: "Technology".into(),
            parent_id: None,
        }])
    }
}

fn project(id: &str) -> Project {
    Project {
        source: ProjectSource::Curseforge,
        id: id.into(),
        slug: format!("p{id}"),
        kind: ContentKind::Mod,
        name: format!("Project {id}"),
        summary: None,
        author: None,
        icon_url: None,
        url: format!("https://www.curseforge.com/minecraft/mc-mods/p{id}"),
        latest_files: Vec::new(),
    }
}

fn file(id: &str, project_id: &str) -> ContentFile {
    ContentFile {
        source: ProjectSource::Curseforge,
        project_id: project_id.into(),
        id: id.into(),
        file_name: format!("file-{id}.jar"),
        size: 1,
        sha1: "a9993e364706816aba3e25717850c26c9cd0d89d".into(),
        page_url: format!("https://www.curseforge.com/minecraft/mc-mods/p{project_id}/files/{id}"),
        download: ContentDownload {
            served_by: PackFileSource::Curseforge,
            url: Some(format!(
                "https://edge.forgecdn.net/files/{id}/file-{id}.jar"
            )),
        },
        display_name: format!("File {id}"),
        version: None,
        release_type: ReleaseType::Release,
        published_at: None,
        game_versions: vec!["1.21.1".into()],
        loaders: vec![ContentLoader::Neoforge],
        dependencies: Vec::new(),
        downloads: None,
        changelog: None,
    }
}

fn latest(file_id: &str, game_version: &str, loader: Option<ContentLoader>) -> LatestFile {
    LatestFile {
        file_id: file_id.into(),
        file_name: format!("file-{file_id}.jar"),
        game_version: game_version.into(),
        loader,
        release_type: ReleaseType::Release,
    }
}

#[tokio::test]
async fn files_are_identified_by_their_fingerprints_through_the_app_and_confirmed_by_hash() {
    let app = FakeApp::default();
    let curseforge = Curseforge::new(&app);
    let hashed = |sha1: &str, fingerprint: u32| HashedFile {
        sha1: sha1.into(),
        fingerprint,
    };
    const CREATE: &str = "a9993e364706816aba3e25717850c26c9cd0d89d";

    let identified = curseforge
        .identify(&[
            hashed(CREATE, 77),
            hashed("bbbb", 5),
            hashed("cccc", 78),
            hashed(CREATE, 77),
        ])
        .await
        .unwrap();

    assert_eq!(
        identified.len(),
        2,
        "a fingerprint alone is no match: the file with the other hash is left out"
    );
    assert_eq!(identified[0].sha1, CREATE);
    assert_eq!(identified[0].project.id, "328085");
    assert_eq!(
        identified[0].file.id, "6641610",
        "of the files with the fingerprint, the one with the hash is taken, not the first"
    );
    assert_eq!(identified[0].version, None);
    assert_eq!(identified[1].sha1, CREATE);
    assert_eq!(*app.asked.lock().unwrap(), ["fingerprints [77, 5, 78]"]);
    assert!(curseforge.identify(&[]).await.unwrap().is_empty());
    assert_eq!(app.asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn the_newest_file_comes_from_what_the_app_lists_next_to_the_project() {
    let mut create = project("328085");
    let mut beta = latest("99", "1.21.1", Some(ContentLoader::Neoforge));
    beta.release_type = ReleaseType::Beta;
    create.latest_files = vec![
        latest("90", "1.21.1", Some(ContentLoader::Forge)),
        latest("88", "1.21.1", Some(ContentLoader::Neoforge)),
        latest("95", "1.20.1", Some(ContentLoader::Neoforge)),
        latest("100", "1.21.1", None),
        beta,
    ];
    let mut faithful = project("1");
    faithful.kind = ContentKind::Resourcepack;
    faithful.latest_files = vec![latest("40", "1.21.1", None), latest("41", "1.20.1", None)];
    let same = project("2");
    let app = FakeApp {
        projects: vec![create, faithful, same],
        ..FakeApp::default()
    };
    let curseforge = Curseforge::new(&app);
    let target = ContentTarget {
        minecraft_version: Some("1.21.1".into()),
        loader: Some(ContentLoader::Neoforge),
    };
    let installed = |project_id: &str, file_id: &str, kind: ContentKind| InstalledContent {
        project_id: project_id.into(),
        file_id: file_id.into(),
        sha1: String::new(),
        kind,
    };

    let newest = curseforge
        .newest(
            &[
                installed("328085", "80", ContentKind::Mod),
                installed("1", "30", ContentKind::Resourcepack),
                installed("2", "5", ContentKind::Mod),
                installed("328085", "88", ContentKind::Mod),
                installed("9", "1", ContentKind::Mod),
            ],
            &target,
            ReleaseLevel::Release,
        )
        .await
        .unwrap();
    let with_betas = curseforge
        .newest(
            &[installed("328085", "88", ContentKind::Mod)],
            &target,
            ReleaseLevel::Beta,
        )
        .await
        .unwrap();

    assert_eq!(
        newest,
        [
            NewestFile {
                project_id: "328085".into(),
                installed_id: "80".into(),
                file_id: "88".into(),
                file_name: "file-88.jar".into(),
                version: None,
            },
            NewestFile {
                project_id: "1".into(),
                installed_id: "30".into(),
                file_id: "40".into(),
                file_name: "file-40.jar".into(),
                version: None,
            },
        ]
    );
    assert_eq!(with_betas.len(), 1);
    assert_eq!(with_betas[0].file_id, "99");
    assert_eq!(
        *app.asked.lock().unwrap(),
        ["projects [328085, 1, 2, 9]", "projects [328085]"]
    );
}

#[tokio::test]
async fn projects_are_asked_for_by_their_numbers_and_answered_in_the_order_asked() {
    let app = FakeApp {
        projects: vec![project("2"), project("1")],
        ..FakeApp::default()
    };
    let curseforge = Curseforge::new(&app);

    let found = curseforge
        .projects(&["1", "not-a-number", "2", "1", "0"])
        .await
        .unwrap();

    assert_eq!(found.len(), 2);
    assert_eq!(found[0].id, "1");
    assert_eq!(found[1].id, "2");
    assert_eq!(*app.asked.lock().unwrap(), ["projects [1, 2]"]);
}

#[tokio::test]
async fn an_id_that_is_not_a_number_is_not_found_without_asking() {
    let app = FakeApp::default();
    let curseforge = Curseforge::new(&app);

    assert!(curseforge.projects(&["AANobbMI"]).await.unwrap().is_empty());
    let details = curseforge.project_details("AANobbMI").await;
    assert!(matches!(details, Err(ContentError::NotFound { .. })));
    let files = curseforge
        .files(
            "AANobbMI",
            &ContentTarget::default(),
            ContentPage::default(),
        )
        .await;
    assert!(matches!(files, Err(ContentError::NotFound { .. })));
    let file = curseforge.file("uMOpc5uV").await;
    assert!(matches!(file, Err(ContentError::NotFound { .. })));
    assert!(app.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn details_hold_what_the_app_answers_and_nothing_curseforge_does_not_name() {
    let app = FakeApp {
        projects: vec![project("7")],
        ..FakeApp::default()
    };
    let curseforge = Curseforge::new(&app);

    let details = curseforge.project_details("7").await.unwrap();

    assert_eq!(details.project.name, "Project 7");
    assert_eq!(details.description, None, "a blank description is none");
    assert_eq!(details.downloads, Some(42));
    assert_eq!(details.followers, None);
    assert_eq!(details.categories, ["Technology"]);
    assert_eq!(details.license, None);
    assert_eq!(
        details.links.source.as_deref(),
        Some("https://github.com/x/y")
    );
    assert_eq!(details.links.discord, None);
    assert_eq!(
        details.created_at.as_deref(),
        Some("2019-01-01T00:00:00.000Z")
    );
    assert_eq!(details.gallery.len(), 1);
    let missing = curseforge.project_details("8").await.unwrap_err();
    assert!(matches!(missing, ContentError::NotFound { .. }));
    assert_eq!(*app.asked.lock().unwrap(), ["project 7", "project 8"]);
}

#[tokio::test]
async fn a_changelog_is_asked_for_by_the_numbers_of_its_project_and_file() {
    let app = FakeApp::default();
    let curseforge = Curseforge::new(&app);

    let changelog = curseforge.changelog("328085", "6641610").await.unwrap();
    assert_eq!(changelog.as_deref(), Some("<p>Fixed</p>"));
    let none = curseforge.changelog("328085", "1").await.unwrap();
    assert_eq!(none, None);
    let odd = curseforge
        .changelog("AANobbMI", "6641610")
        .await
        .unwrap_err();
    assert!(matches!(odd, ContentError::NotFound { .. }));
    assert_eq!(
        *app.asked.lock().unwrap(),
        ["changelog 328085 6641610", "changelog 328085 1"]
    );
}

#[tokio::test]
async fn a_changelog_read_once_is_not_asked_for_again() {
    let app = FakeApp::default();
    let curseforge = Curseforge::new(&app);
    let changelogs = Changelogs::new();

    for _ in 0..2 {
        let changelog = changelogs
            .get(&curseforge, "328085", "6641610")
            .await
            .unwrap();
        assert_eq!(changelog.as_deref(), Some("<p>Fixed</p>"));
        let none = changelogs.get(&curseforge, "328085", "1").await.unwrap();
        assert_eq!(none, None);
    }
    assert_eq!(
        *app.asked.lock().unwrap(),
        ["changelog 328085 6641610", "changelog 328085 1"]
    );
}

#[tokio::test]
async fn the_codes_of_the_app_become_the_errors_of_a_site() {
    let app = FakeApp::default();
    let error = Curseforge::new(&app).file("5").await.unwrap_err();
    assert!(matches!(error, ContentError::NotFound { .. }));
    assert_eq!(*error.site(), ProjectSource::Curseforge);

    for (status, code, expected) in [
        (503, Some(ErrorCode::ContentUnavailable), "unavailable"),
        (502, None, "unavailable"),
        (429, None, "unavailable"),
        (404, Some(ErrorCode::ProjectNotFound), "not found"),
        (404, None, "not found"),
        (403, Some(ErrorCode::Unknown), "refused"),
        (403, Some(ErrorCode::NotAMember), "no access"),
        (403, Some(ErrorCode::Banned), "no access"),
    ] {
        let app = FakeApp {
            refusal: Some((status, code)),
            ..FakeApp::default()
        };
        let error = Curseforge::new(&app)
            .files("1", &ContentTarget::default(), ContentPage::default())
            .await
            .unwrap_err();
        let got = match error {
            ContentError::Unavailable { status: got, .. } => {
                assert_eq!(got, status);
                "unavailable"
            }
            ContentError::NotFound { .. } => "not found",
            ContentError::Refused { message, .. } => {
                assert_eq!(message, "no");
                "refused"
            }
            ContentError::NoAccess { .. } => "no access",
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(got, expected, "{status} {code:?}");
    }
}

#[test]
fn session_errors_of_the_app_are_kept_apart_from_a_needed_update() {
    let error = app_error(ApiError::NoSession);
    assert!(matches!(
        error,
        ContentError::Session {
            source: ApiError::NoSession,
            ..
        }
    ));
    let error = app_error(ApiError::SignedOut { code: None });
    assert!(matches!(error, ContentError::Session { .. }));
    let error = app_error(ApiError::UpdateRequired);
    assert!(matches!(error, ContentError::UpdateRequired { .. }));
    assert_eq!(*error.site(), ProjectSource::Curseforge);
}

#[tokio::test]
async fn a_page_past_the_results_curseforge_lists_is_empty_without_asking_the_app() {
    let app = FakeApp::default();
    let curseforge = Curseforge::new(&app);
    let page_of = |page| ContentPage { page, limit: 20 };
    let query = |page| ContentQuery {
        text: "x".into(),
        kind: ContentKind::Mod,
        target: ContentTarget::default(),
        filters: ContentFilters::default(),
        page: page_of(page),
    };

    let last = curseforge.search(&query(499)).await.unwrap();
    assert_eq!(app.asked.lock().unwrap().len(), 1);
    assert!(last.projects.is_empty());

    for past in [500, 9999, u32::MAX] {
        let found = curseforge.search(&query(past)).await.unwrap();
        assert!(found.projects.is_empty());
        assert_eq!(found.pagination.page, past);
        let files = curseforge
            .files("1", &ContentTarget::default(), page_of(past))
            .await
            .unwrap();
        assert!(files.files.is_empty());
    }
    assert_eq!(app.asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn pages_are_asked_for_within_what_the_app_accepts() {
    let app = FakeApp::default();
    let curseforge = Curseforge::new(&app);
    let query = ContentQuery {
        text: "x".into(),
        kind: ContentKind::Mod,
        target: ContentTarget::default(),
        filters: ContentFilters::default(),
        page: ContentPage {
            page: 0,
            limit: 500,
        },
    };

    curseforge.search(&query).await.unwrap();
    curseforge
        .files(
            "1",
            &ContentTarget::default(),
            ContentPage { page: 2, limit: 0 },
        )
        .await
        .unwrap();

    assert_eq!(
        *app.asked.lock().unwrap(),
        ["search x mod limit 50", "files 1 page 2 limit 1"]
    );
}

#[tokio::test]
async fn a_pack_search_takes_the_picked_loader_and_version_as_its_target_within_the_fit() {
    let app = FakeApp::default();
    let curseforge = Curseforge::new(&app);
    let fit = PackFit {
        loaders: vec![ContentLoader::Neoforge, ContentLoader::Fabric],
        minecraft_versions: vec!["1.21.1".into(), "1.20.1".into()],
    };
    let query = ContentQuery {
        text: "sky".into(),
        kind: ContentKind::Modpack,
        target: ContentTarget::default(),
        filters: ContentFilters::default(),
        page: ContentPage::default(),
    };
    let picked = ContentQuery {
        filters: ContentFilters {
            loader: Some(ContentLoader::Fabric),
            minecraft_version: Some("1.20.1".into()),
            ..ContentFilters::default()
        },
        ..query.clone()
    };

    curseforge.search_packs(&query, &fit).await.unwrap();
    curseforge.search_packs(&picked, &fit).await.unwrap();

    assert_eq!(
        *app.asked.lock().unwrap(),
        [
            "search sky modpack limit 20",
            "search sky modpack limit 20 for 1.20.1 on fabric"
        ],
        "without a pick the search is not narrowed: CurseForge cannot be asked for two loaders at once"
    );

    for filters in [
        ContentFilters {
            loader: Some(ContentLoader::Forge),
            ..ContentFilters::default()
        },
        ContentFilters {
            minecraft_version: Some("1.18.2".into()),
            ..ContentFilters::default()
        },
    ] {
        let outside = ContentQuery {
            filters,
            ..query.clone()
        };
        let found = curseforge.search_packs(&outside, &fit).await.unwrap();
        assert!(found.projects.is_empty());
        assert_eq!(found.pagination.total, 0);
    }
    assert_eq!(
        app.asked.lock().unwrap().len(),
        2,
        "a pick outside the fit asks nothing"
    );
}

#[tokio::test]
async fn a_quilt_instance_finds_fabric_mods_and_keeps_a_projects_own_quilt_files() {
    let fabric_only = ContentFile {
        loaders: vec![ContentLoader::Fabric],
        ..file("70", "7")
    };
    let quilt = ContentFile {
        loaders: vec![ContentLoader::Quilt],
        ..file("81", "8")
    };
    let both = ContentFile {
        loaders: vec![ContentLoader::Fabric],
        ..file("80", "8")
    };
    let mut seven = project("7");
    seven.latest_files = vec![
        latest("70", "1.21.1", Some(ContentLoader::Fabric)),
        latest("75", "1.21.1", Some(ContentLoader::Neoforge)),
    ];
    let mut eight = project("8");
    eight.latest_files = vec![
        latest("81", "1.21.1", Some(ContentLoader::Quilt)),
        latest("90", "1.21.1", Some(ContentLoader::Fabric)),
    ];
    let app = FakeApp {
        projects: vec![seven, eight],
        files: vec![fabric_only, quilt, both],
        ..FakeApp::default()
    };
    let curseforge = Curseforge::new(&app);
    let target = ContentTarget {
        minecraft_version: Some("1.21.1".into()),
        loader: Some(ContentLoader::Quilt),
    };
    let search = |kind: ContentKind| ContentQuery {
        text: "x".into(),
        kind,
        target: target.clone(),
        filters: ContentFilters::default(),
        page: ContentPage::default(),
    };

    curseforge.search(&search(ContentKind::Mod)).await.unwrap();
    curseforge
        .search(&search(ContentKind::Modpack))
        .await
        .unwrap();
    let of_seven = curseforge
        .files("7", &target, ContentPage::default())
        .await
        .unwrap();
    let of_eight = curseforge
        .files("8", &target, ContentPage::default())
        .await
        .unwrap();
    let installed = |project_id: &str| InstalledContent {
        project_id: project_id.into(),
        file_id: "60".into(),
        sha1: String::new(),
        kind: ContentKind::Mod,
    };
    let newest = curseforge
        .newest(
            &[installed("7"), installed("8")],
            &target,
            ReleaseLevel::Release,
        )
        .await
        .unwrap();

    assert_eq!(of_seven.files[0].id, "70");
    assert_eq!(of_eight.files.len(), 1);
    assert_eq!(of_eight.files[0].id, "81");
    let offered: Vec<_> = newest.iter().map(|file| file.file_id.as_str()).collect();
    assert_eq!(
        offered,
        ["70", "81"],
        "a project's own Quilt build wins over its newer Fabric one"
    );
    assert_eq!(
        *app.asked.lock().unwrap(),
        [
            "search x mod limit 20 for 1.21.1 on fabric",
            "search x modpack limit 20 for 1.21.1 on quilt",
            "files 7 page 0 limit 20 on quilt",
            "files 7 page 0 limit 20 on fabric",
            "files 8 page 0 limit 20 on quilt",
            "projects [7, 8]",
        ]
    );
}

#[tokio::test]
async fn files_are_asked_for_by_their_ids_at_once_and_answered_in_the_order_asked() {
    let app = FakeApp {
        files: vec![file("5", "328085"), file("9", "7")],
        ..FakeApp::default()
    };
    let curseforge = Curseforge::new(&app);

    let found = curseforge
        .files_by_id(&["9", "x", "5", "9", "0", "2"])
        .await
        .unwrap();

    assert_eq!(found.len(), 2);
    assert_eq!(found[0].id, "9");
    assert_eq!(found[1].id, "5");
    assert_eq!(
        *app.asked.lock().unwrap(),
        ["files by id [9, 5, 2]"],
        "each number once, what is no number never"
    );
    assert!(curseforge.files_by_id(&["x"]).await.unwrap().is_empty());
    assert_eq!(app.asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_few_files_for_a_plan_are_asked_for_one_by_one_and_all_at_once() {
    let app = FakeApp {
        files: vec![file("5", "328085"), file("9", "7")],
        meeting: Some(tokio::sync::Barrier::new(3)),
        ..FakeApp::default()
    };
    let curseforge = Curseforge::new(&app);

    let found = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        curseforge.few_files_by_id(&["9", "x", "5", "9", "2"]),
    )
    .await
    .expect("the three questions are out together, not one after another")
    .unwrap();

    let ids: Vec<&str> = found.iter().map(|file| file.id.as_str()).collect();
    assert_eq!(
        ids,
        ["9", "5"],
        "in the order asked, one the app does not know left out"
    );
    assert_eq!(
        *app.asked.lock().unwrap(),
        ["file 9", "file 5", "file 2"],
        "no batch is spent"
    );
}

#[tokio::test]
async fn more_than_four_files_for_a_plan_are_asked_for_in_one_batch() {
    let app = FakeApp {
        files: vec![file("5", "328085")],
        ..FakeApp::default()
    };

    let found = Curseforge::new(&app)
        .few_files_by_id(&["1", "2", "3", "4", "5"])
        .await
        .unwrap();

    assert_eq!(found.len(), 1);
    assert_eq!(*app.asked.lock().unwrap(), ["files by id [1, 2, 3, 4, 5]"]);
}

#[tokio::test]
async fn a_few_files_for_a_plan_fail_as_the_app_refuses_one() {
    let app = FakeApp {
        refusal: Some((429, None)),
        ..FakeApp::default()
    };

    let error = Curseforge::new(&app)
        .few_files_by_id(&["9", "5"])
        .await
        .unwrap_err();

    assert!(matches!(
        error,
        ContentError::Unavailable { status: 429, .. }
    ));
}

#[tokio::test]
async fn categories_are_asked_of_the_app_by_kind() {
    let app = FakeApp::default();

    let found = Curseforge::new(&app)
        .categories(&ContentKind::Shader)
        .await
        .unwrap();

    assert_eq!(found[0].name, "Technology");
    assert_eq!(*app.asked.lock().unwrap(), ["categories shader"]);
}

#[tokio::test]
async fn with_a_key_curseforge_is_asked_first_and_the_app_once_the_key_is_refused() {
    use crate::{
        key::tests::MemoryStore,
        key::KeyStatus,
        testing::{lines_of, Site},
    };

    let site = Site::open().await;
    site.page(
        "/mods",
        r#"{"data":[{"id":7,"classId":6,"slug":"seven","name":"Seven","links":{"websiteUrl":"https://www.curseforge.com/minecraft/mc-mods/seven"}}]}"#,
    );
    let store = Arc::new(MemoryStore::holding("$2a$10$stored"));
    let key = Arc::new(CurseforgeKey::at(store, &site.url("")));
    let app = FakeApp {
        projects: vec![project("7")],
        ..FakeApp::default()
    };
    let curseforge = Curseforge::with_key(&app, key.clone());

    let found = curseforge.projects(&["7"]).await.unwrap();
    assert_eq!(found[0].name, "Seven", "CurseForge itself answered");
    let missing = curseforge.file("9").await.unwrap_err();
    assert!(
        matches!(missing, ContentError::NotFound { .. }),
        "what CurseForge does not know, the app is not asked about"
    );
    assert!(app.asked.lock().unwrap().is_empty());
    assert_eq!(key.status().await, KeyStatus::Set);

    site.answer("/mods/7/files", 403, "", "");
    site.page("/games/432", r#"{"data":{"id":432}}"#);
    let listed = curseforge
        .files("7", &ContentTarget::default(), ContentPage::default())
        .await
        .unwrap();
    assert!(listed.files.is_empty());
    assert_eq!(
        *app.asked.lock().unwrap(),
        ["files 7 page 0 limit 20"],
        "the app answered the one question CurseForge refused"
    );
    assert_eq!(
        key.status().await,
        KeyStatus::Set,
        "a refusal of one question is no verdict while the check passes"
    );
    assert_eq!(
        lines_of(&site)[2..],
        ["GET /mods/7/files?index=0&pageSize=20", "GET /games/432"]
    );
    curseforge
        .files("7", &ContentTarget::default(), ContentPage::default())
        .await
        .unwrap();
    assert_eq!(
        site.requests().len(),
        6,
        "the next question is asked directly again"
    );

    site.answer("/games/432", 403, "", "");
    curseforge
        .files("7", &ContentTarget::default(), ContentPage::default())
        .await
        .unwrap();
    assert_eq!(key.status().await, KeyStatus::Refused);
    assert_eq!(app.asked.lock().unwrap().len(), 3);

    let again = curseforge.projects(&["7"]).await.unwrap();
    assert_eq!(again[0].name, "Project 7", "the app's answer from now on");
    assert_eq!(site.requests().len(), 8, "CurseForge is not asked again");
    assert!(Curseforge::new(&app).projects(&["7"]).await.is_ok());
    assert_eq!(site.requests().len(), 8);
}

#[tokio::test]
async fn with_a_key_the_app_answers_while_curseforge_holds_the_key_off() {
    use crate::{key::tests::MemoryStore, key::KeyStatus, testing::Site};

    let site = Site::open().await;
    site.answer("/mods", 429, "Retry-After: 3600\r\n", "");
    let store = Arc::new(MemoryStore::holding("$2a$10$stored"));
    let key = Arc::new(CurseforgeKey::at(store, &site.url("")));
    let app = FakeApp {
        projects: vec![project("7")],
        ..FakeApp::default()
    };
    let curseforge = Curseforge::with_key(&app, key.clone());

    let found = curseforge.projects(&["7"]).await.unwrap();

    assert_eq!(
        found[0].name, "Project 7",
        "the app answered the question CurseForge did not"
    );
    assert_eq!(site.requests().len(), 1);
    assert_eq!(
        key.status().await,
        KeyStatus::Set,
        "a rate limit is no verdict on the key"
    );

    curseforge.projects(&["7"]).await.unwrap();
    assert_eq!(
        site.requests().len(),
        1,
        "CurseForge is not asked again while it holds the key off"
    );
    assert_eq!(*app.asked.lock().unwrap(), ["projects [7]", "projects [7]"]);

    let not_a_member = FakeApp {
        refusal: Some((403, Some(ErrorCode::NotAMember))),
        ..FakeApp::default()
    };
    let error = Curseforge::with_key(&not_a_member, key.clone())
        .projects(&["7"])
        .await
        .unwrap_err();
    assert!(
        matches!(error, ContentError::Unavailable { status: 429, .. }),
        "a player the app does not answer for keeps CurseForge's own error: {error:?}"
    );
    assert_eq!(site.requests().len(), 1);
}

#[tokio::test]
async fn with_a_key_the_app_answers_when_curseforge_cannot_be_reached() {
    use crate::{key::tests::MemoryStore, key::KeyStatus};

    let unreachable = launcher_testing::unreachable_url();
    let store = Arc::new(MemoryStore::holding("$2a$10$stored"));
    let key = Arc::new(CurseforgeKey::at(store, &unreachable));
    let app = FakeApp {
        projects: vec![project("7")],
        ..FakeApp::default()
    };
    let curseforge = Curseforge::with_key(&app, key.clone());

    let found = curseforge.projects(&["7"]).await.unwrap();

    assert_eq!(found[0].name, "Project 7");
    assert_eq!(*app.asked.lock().unwrap(), ["projects [7]"]);
    assert_eq!(key.status().await, KeyStatus::Set);

    curseforge.projects(&["7"]).await.unwrap();
    assert_eq!(
        app.asked.lock().unwrap().len(),
        2,
        "the app answers the next question too, while CurseForge is left alone"
    );

    let signed_out = FakeApp {
        no_session: true,
        ..FakeApp::default()
    };
    let error = Curseforge::with_key(&signed_out, key.clone())
        .projects(&["7"])
        .await
        .unwrap_err();
    assert!(
        matches!(error, ContentError::Unreachable { .. }),
        "a player the app has no session for keeps CurseForge's own error: {error:?}"
    );
}
