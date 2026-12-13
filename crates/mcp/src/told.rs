//! What the tools answer: the launcher's own records, with what only the window needs (pictures, download addresses) left out and the names a tool's arguments use.

use launcher_api::{ContentFile, PackFolder, Pagination, ProjectHit};
use launcher_content::ProjectDetails;
use launcher_game::{CrashReport, LogFile, LogLines};
use launcher_install::{
    ContentHits, ContentItem, ContentOrigin, ContentUpdateRows, ContentVersions, Instance,
    LoaderVersion, Origin, PackHits, PackState, PackVersions,
};
use serde_json::{json, Map, Value};

use crate::asked::Kind;

const DESCRIPTION_MOST_LETTERS: usize = 20_000;
const MOST_CRASH_REPORTS: usize = 10;

/// The value without the keys that hold nothing, which a model would read for no gain.
pub(crate) fn without_nulls(value: Value) -> Value {
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .filter(|(_, held)| !held.is_null())
                .map(|(name, held)| (name, without_nulls(held)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(without_nulls).collect()),
        other => other,
    }
}

pub(crate) fn instance(instance: &Instance, state: Option<&PackState>, running: bool) -> Value {
    let (from, modpack_project_id) = match &instance.origin {
        Origin::Createrington { slug } => ("createrington", Some(slug.clone())),
        Origin::Custom { .. } => ("custom", None),
        Origin::Modrinth { project_id, .. } => ("modrinth", project_id.clone()),
        Origin::Curseforge { project_id, .. } => ("curseforge", project_id.clone()),
    };
    let game = state.and_then(|state| state.game.as_ref());
    json!({
        "id": instance.id,
        "name": instance.name,
        "folder": instance.folder().to_string_lossy(),
        "from": from,
        "modpack_project_id": modpack_project_id,
        "modpack_version": state.and_then(|state| state.installed.as_ref()),
        "minecraft_version": game.map(|game| &game.minecraft_version),
        "loader": game.and_then(|game| game.loader),
        "loader_version": game.and_then(|game| game.loader_version.as_ref()),
        "running": running,
    })
}

pub(crate) fn contents(items: &[ContentItem], only: Option<Kind>) -> Value {
    items
        .iter()
        .filter(|item| only.is_none_or(|only| only == kind_in(item.entry.folder)))
        .map(content)
        .collect()
}

fn kind_in(folder: PackFolder) -> Kind {
    match folder {
        PackFolder::Mods => Kind::Mod,
        PackFolder::Resourcepacks => Kind::Resourcepack,
        PackFolder::Shaderpacks => Kind::Shader,
    }
}

fn content(item: &ContentItem) -> Value {
    let entry = &item.entry;
    let from = match entry.origin {
        ContentOrigin::Pack { .. } => "modpack",
        ContentOrigin::Added { .. } => "added",
        ContentOrigin::ByHand => "by_hand",
    };
    let project = entry.project_key();
    json!({
        "path": entry.path,
        "kind": kind_in(entry.folder).content().name(),
        "name": item.title,
        "version": item.version,
        "enabled": entry.enabled,
        "from": from,
        "site": project.as_ref().map(|project| project.source.name()),
        "project_id": project.as_ref().map(|project| &project.id),
    })
}

pub(crate) fn hits(hits: &ContentHits) -> Value {
    let projects: Vec<Value> = hits
        .projects
        .iter()
        .map(|found| {
            let installed = found.installed.as_ref().map(|installed| &installed.path);
            with(hit(&found.hit), "installed", json!(installed))
        })
        .collect();
    let mut told = paged("projects", projects, &hits.pagination);
    told.insert("sort".to_owned(), json!(hits.sort));
    told.insert(
        "minecraft_version".to_owned(),
        json!(hits.target.minecraft_version),
    );
    told.insert(
        "loader".to_owned(),
        json!(hits.target.loader.as_ref().map(|loader| loader.name())),
    );
    Value::Object(told)
}

pub(crate) fn pack_hits(hits: &PackHits) -> Value {
    let projects: Vec<Value> = hits
        .projects
        .iter()
        .map(|found| with(hit(&found.hit), "instance", json!(found.instance)))
        .collect();
    let mut told = paged("modpacks", projects, &hits.pagination);
    told.insert("sort".to_owned(), json!(hits.sort));
    Value::Object(told)
}

fn hit(hit: &ProjectHit) -> Value {
    let project = &hit.project;
    json!({
        "id": project.id,
        "slug": project.slug,
        "name": project.name,
        "summary": project.summary,
        "author": project.author,
        "downloads": hit.downloads,
        "page_url": project.url,
    })
}

pub(crate) fn details(details: &ProjectDetails) -> Value {
    let project = &details.project;
    let description = details.description.as_deref().map(cut);
    json!({
        "site": project.source.name(),
        "id": project.id,
        "slug": project.slug,
        "kind": project.kind.name(),
        "name": project.name,
        "summary": project.summary,
        "author": project.author,
        "page_url": project.url,
        "description": description.as_ref().map(|description| description.text),
        "description_cut_off": description.as_ref().is_some_and(|description| description.cut_off).then_some(true),
        "downloads": details.downloads,
        "followers": details.followers,
        "categories": details.categories,
        "license": details.license,
        "source_url": details.links.source,
        "issues_url": details.links.issues,
        "wiki_url": details.links.wiki,
        "discord_url": details.links.discord,
        "created_at": details.created_at,
        "updated_at": details.updated_at,
    })
}

struct Cut<'a> {
    text: &'a str,
    cut_off: bool,
}

fn cut(text: &str) -> Cut<'_> {
    match text.char_indices().nth(DESCRIPTION_MOST_LETTERS) {
        Some((end, _)) => Cut {
            text: &text[..end],
            cut_off: true,
        },
        None => Cut {
            text,
            cut_off: false,
        },
    }
}

pub(crate) fn versions(versions: &ContentVersions) -> Value {
    let files: Vec<Value> = versions.files.iter().map(file).collect();
    let mut told = paged("files", files, &versions.pagination);
    told.insert(
        "minecraft_version".to_owned(),
        json!(versions.target.minecraft_version),
    );
    told.insert(
        "loader".to_owned(),
        json!(versions.target.loader.as_ref().map(|loader| loader.name())),
    );
    told.insert("installed_file_id".to_owned(), json!(versions.installed));
    told.insert(
        "newest_file_id".to_owned(),
        json!(versions.newest.as_ref().map(|newest| &newest.id)),
    );
    Value::Object(told)
}

pub(crate) fn pack_versions(versions: &PackVersions) -> Value {
    let files: Vec<Value> = versions
        .files
        .iter()
        .map(|version| with(file(&version.file), "installable", json!(version.fits)))
        .collect();
    let mut told = paged("versions", files, &versions.pagination);
    told.insert("installed_version_id".to_owned(), json!(versions.held));
    told.insert("newest_version_id".to_owned(), json!(versions.newest));
    Value::Object(told)
}

fn file(file: &ContentFile) -> Value {
    let needs: Vec<Value> = file
        .dependencies
        .iter()
        .map(|needed| {
            json!({
                "site": needed.source.name(),
                "project_id": needed.project_id,
                "required": needed.required,
            })
        })
        .collect();
    let loaders: Vec<&str> = file.loaders.iter().map(|loader| loader.name()).collect();
    json!({
        "id": file.id,
        "name": file.display_name,
        "file_name": file.file_name,
        "version": file.version,
        "release_type": file.release_type.name(),
        "published_at": file.published_at,
        "minecraft_versions": file.game_versions,
        "loaders": loaders,
        "size": file.size,
        "downloads": file.downloads,
        "needs": needs,
    })
}

pub(crate) fn updates(rows: &ContentUpdateRows) -> Value {
    let updates: Vec<Value> = rows
        .updates
        .iter()
        .map(|row| {
            let newest = &row.update.newest;
            json!({
                "path": row.update.path,
                "site": row.source.name(),
                "project_id": newest.project_id,
                "installed_file_id": newest.installed_id,
                "newest_file_id": newest.file_id,
                "newest_file_name": newest.file_name,
                "newest_version": newest.version,
            })
        })
        .collect();
    json!({
        "updates": updates,
        "may_be_out_of_date": rows.stale.then_some(true),
    })
}

pub(crate) fn loader_versions(versions: &[LoaderVersion]) -> Value {
    versions
        .iter()
        .map(|version| json!({ "version": version.version, "stable": version.stable }))
        .collect()
}

/// Where a log or a crash report lies, how large it is and how old. `now` is the moment its age counts back from, in seconds since 1970.
pub(crate) fn log_file(file: &LogFile, now: u64) -> Value {
    json!({
        "file": file.path.to_string_lossy(),
        "size_bytes": file.bytes,
        "written_seconds_ago": file.written.map(|written| now.saturating_sub(written)),
    })
}

/// Lines of a log or of a crash report, with where they lie in it.
pub(crate) fn lines(lines: &LogLines) -> Value {
    let (first, last) = lines.span.unzip();
    json!({
        "lines_in_file": lines.lines_in_all,
        "lines_matching": lines.matching,
        "first_line": first,
        "last_line": last,
        "line_cut": lines.line_cut.then_some(true),
        "start_left_out": lines.start_left_out.then_some(true),
        "text": lines.text,
    })
}

/// The newest crash reports of an instance, as `reports` orders them.
pub(crate) fn crash_reports<'a>(
    reports: impl IntoIterator<Item = &'a CrashReport>,
    now: u64,
) -> Value {
    reports
        .into_iter()
        .take(MOST_CRASH_REPORTS)
        .map(|report| {
            with(
                log_file(&report.file, now),
                "name",
                report.name.clone().into(),
            )
        })
        .collect()
}

/// `told` with every field of `more`.
pub(crate) fn joined(mut told: Value, more: Value) -> Value {
    if let (Value::Object(fields), Value::Object(more)) = (&mut told, more) {
        fields.extend(more);
    }
    told
}

fn paged(named: &str, items: Vec<Value>, pagination: &Pagination) -> Map<String, Value> {
    let mut told = Map::new();
    told.insert(named.to_owned(), Value::Array(items));
    told.insert("page".to_owned(), json!(pagination.page));
    told.insert("pages".to_owned(), json!(pagination.total_pages));
    told.insert("total".to_owned(), json!(pagination.total));
    told
}

pub(crate) fn with(mut told: Value, name: &str, held: Value) -> Value {
    if let Value::Object(fields) = &mut told {
        fields.insert(name.to_owned(), held);
    }
    told
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_that_hold_nothing_are_left_out_at_every_depth() {
        let told = without_nulls(json!({
            "name": "Sodium",
            "version": null,
            "files": [{ "id": "a", "downloads": null }],
            "enabled": false,
        }));
        assert_eq!(
            told,
            json!({ "name": "Sodium", "files": [{ "id": "a" }], "enabled": false })
        );
    }

    #[test]
    fn a_long_description_ends_at_a_whole_letter_and_says_it_was_cut() {
        let long = "é".repeat(DESCRIPTION_MOST_LETTERS + 5);
        let ended = cut(&long);
        assert!(ended.cut_off);
        assert_eq!(ended.text.chars().count(), DESCRIPTION_MOST_LETTERS);

        let whole = cut("short");
        assert!(!whole.cut_off);
        assert_eq!(whole.text, "short");
    }

    #[test]
    fn a_search_result_is_told_without_its_pictures_and_with_the_file_the_instance_holds() {
        let found: ProjectHit = serde_json::from_value(json!({
            "source": "modrinth",
            "id": "AANobbMI",
            "slug": "sodium",
            "kind": "mod",
            "name": "Sodium",
            "summary": "A rendering engine.",
            "author": null,
            "iconUrl": "https://cdn.modrinth.com/icon.webp",
            "url": "https://modrinth.com/mod/sodium",
            "downloads": 12,
        }))
        .unwrap();

        let told = without_nulls(with(hit(&found), "installed", json!("mods/sodium.jar")));
        assert_eq!(
            told,
            json!({
                "id": "AANobbMI",
                "slug": "sodium",
                "name": "Sodium",
                "summary": "A rendering engine.",
                "downloads": 12,
                "page_url": "https://modrinth.com/mod/sodium",
                "installed": "mods/sodium.jar",
            })
        );
    }

    #[test]
    fn a_file_is_told_by_where_it_lies_and_its_lines_with_where_they_lie_in_it() {
        let file = LogFile {
            path: "logs/game.log".into(),
            bytes: 700,
            written: Some(1_000),
        };
        let read = LogLines {
            lines_in_all: 40,
            span: Some((31, 40)),
            text: "the end".into(),
            ..LogLines::default()
        };
        assert_eq!(
            without_nulls(joined(log_file(&file, 1_090), lines(&read))),
            json!({
                "file": "logs/game.log",
                "size_bytes": 700,
                "written_seconds_ago": 90,
                "lines_in_file": 40,
                "first_line": 31,
                "last_line": 40,
                "text": "the end",
            })
        );

        let found = LogLines {
            span: None,
            matching: Some(0),
            line_cut: true,
            start_left_out: true,
            ..read
        };
        assert_eq!(
            without_nulls(lines(&found)),
            json!({
                "lines_in_file": 40,
                "lines_matching": 0,
                "line_cut": true,
                "start_left_out": true,
                "text": "the end",
            })
        );
        let later = LogFile {
            written: Some(2_000),
            ..file
        };
        assert_eq!(log_file(&later, 1_090)["written_seconds_ago"], 0);
    }

    #[test]
    fn a_list_names_its_page_and_how_many_there_are() {
        let pagination = Pagination {
            page: 1,
            limit: 20,
            total: 45,
            total_pages: 3,
        };
        let told = Value::Object(paged("files", vec![json!({ "id": "a" })], &pagination));
        assert_eq!(
            told,
            json!({ "files": [{ "id": "a" }], "page": 1, "pages": 3, "total": 45 })
        );
    }
}
