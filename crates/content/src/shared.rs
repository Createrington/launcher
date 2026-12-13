use launcher_api::{ContentFiles, ContentPage, ContentSearch, Pagination};

pub(crate) mod curseforge;

/// A text a site left blank is no text.
pub(crate) fn non_empty(text: Option<String>) -> Option<String> {
    text.filter(|text| !text.trim().is_empty())
}

/// One page's pagination for a list of `total` items.
pub(crate) fn pagination(page: u32, limit: u32, total: u64) -> Pagination {
    let total = u32::try_from(total).unwrap_or(u32::MAX);
    Pagination {
        page,
        limit,
        total,
        total_pages: total.div_ceil(limit),
    }
}

/// The page of a search that found nothing, also for a search that asks the site nothing.
pub(crate) fn nothing_found(page: ContentPage) -> ContentSearch {
    let page = page.clamped();
    ContentSearch {
        projects: Vec::new(),
        pagination: pagination(page.page, page.limit, 0),
    }
}

/// The page of a project's files that holds none, also for a page the site is not asked for.
pub(crate) fn no_files(page: ContentPage) -> ContentFiles {
    let page = page.clamped();
    ContentFiles {
        files: Vec::new(),
        pagination: pagination(page.page, page.limit, 0),
    }
}

/// Each item once, in the order it first came.
pub(crate) fn distinct<T: PartialEq>(items: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut kept = Vec::new();
    for item in items {
        if !kept.contains(&item) {
            kept.push(item);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinct_keeps_the_first_of_each_in_the_order_they_came() {
        assert_eq!(distinct([3, 1, 3, 2, 1]), [3, 1, 2]);
        assert_eq!(distinct(["b", "a", "b"]), ["b", "a"]);
        assert!(distinct(Vec::<u8>::new()).is_empty());
    }

    #[test]
    fn a_blank_text_is_none() {
        assert_eq!(non_empty(Some(" \n".into())), None);
        assert_eq!(non_empty(Some(" a ".into())), Some(" a ".into()));
        assert_eq!(non_empty(None), None);
    }

    #[test]
    fn a_search_that_found_nothing_is_an_empty_page_within_the_limits() {
        let nothing = nothing_found(ContentPage {
            page: 2,
            limit: 5000,
        });

        assert!(nothing.projects.is_empty());
        assert_eq!(nothing.pagination.page, 2);
        assert_eq!(
            nothing.pagination.limit,
            launcher_api::CONTENT_MAX_PAGE_SIZE
        );
        assert_eq!(nothing.pagination.total, 0);
        assert_eq!(nothing.pagination.total_pages, 0);
    }
}
