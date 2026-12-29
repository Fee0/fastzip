use std::collections::HashSet;

#[derive(Clone, Debug, Default)]
pub(crate) struct NameFilter {
    only: Option<HashSet<String>>,
    include: Vec<String>,
    exclude: Vec<String>,
}

impl NameFilter {
    pub(crate) fn only(&mut self, names: impl IntoIterator<Item = String>) {
        let without_trailing_slash = |name: String| name.trim_end_matches('/').to_owned();
        self.only = Some(names.into_iter().map(without_trailing_slash).collect());
    }

    pub(crate) fn include(&mut self, pattern: impl Into<String>) {
        self.include.push(normalized(pattern.into()));
    }

    pub(crate) fn exclude(&mut self, pattern: impl Into<String>) {
        self.exclude.push(normalized(pattern.into()));
    }

    pub(crate) fn selected_names(&self) -> impl Iterator<Item = &str> {
        self.only.iter().flatten().map(String::as_str)
    }

    pub(crate) fn admits(&self, name: &str) -> bool {
        self.is_selected(name)
            && !self.excludes(name)
            && (self.include.is_empty() || matches_any(&self.include, name))
    }

    fn is_selected(&self, name: &str) -> bool {
        self.only.as_ref().is_none_or(|only| {
            name_and_parent_folders(name.trim_end_matches('/'))
                .any(|candidate| only.contains(candidate))
        })
    }

    pub(crate) fn excludes(&self, name: &str) -> bool {
        matches_any(&self.exclude, name)
    }
}

fn normalized(pattern: String) -> String {
    let pattern = if cfg!(windows) {
        pattern.replace('\\', "/")
    } else {
        pattern
    };
    without_current_folder(&pattern).to_owned()
}

fn without_current_folder(name: &str) -> &str {
    name.trim_start_matches("./")
}

fn matches_any(patterns: &[String], name: &str) -> bool {
    let name = without_current_folder(name).trim_end_matches('/');
    patterns.iter().any(|pattern| {
        let pattern = pattern.trim_end_matches('/');
        name_and_parent_folders(name).any(|candidate| {
            if pattern.contains('/') {
                matches(pattern.as_bytes(), candidate.as_bytes())
            } else {
                matches(pattern.as_bytes(), last_component(candidate).as_bytes())
            }
        })
    })
}

pub(crate) fn name_and_parent_folders(name: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(name), |name| {
        name.rsplit_once('/').map(|(parent, _)| parent)
    })
}

pub(crate) fn last_component(name: &str) -> &str {
    name.rsplit_once('/').map_or(name, |(_, last)| last)
}

#[derive(Clone, Copy)]
struct RetryPoint {
    pattern: usize,
    name: usize,
    crosses_folders: bool,
}

fn matches(pattern: &[u8], name: &[u8]) -> bool {
    let (mut p, mut n) = (0, 0);
    let mut within_folder: Option<RetryPoint> = None;
    let mut across_folders: Option<RetryPoint> = None;
    loop {
        if pattern[p..].starts_with(b"*") {
            let crosses_folders = pattern[p..].starts_with(b"**");
            p += if crosses_folders { 2 } else { 1 };
            let retry = RetryPoint {
                pattern: p,
                name: n,
                crosses_folders,
            };
            if crosses_folders {
                across_folders = Some(retry);
                within_folder = None;
            } else {
                within_folder = Some(retry);
            }
            continue;
        }
        if p == pattern.len() && n == name.len() {
            return true;
        }
        if let (Some(&expected), Some(&found)) = (pattern.get(p), name.get(n)) {
            let matched_len = match expected {
                b'?' if found != b'/' => len_of_utf8_character(found),
                literal if literal == found => 1,
                _ => 0,
            };
            if matched_len > 0 {
                p += 1;
                n += matched_len;
                continue;
            }
        }
        let Some(retry) = [&mut within_folder, &mut across_folders]
            .into_iter()
            .flatten()
            .find(|retry| {
                retry.name < name.len() && (retry.crosses_folders || name[retry.name] != b'/')
            })
        else {
            return false;
        };
        retry.name += len_of_utf8_character(name[retry.name]);
        (p, n) = (retry.pattern, retry.name);
    }
}

fn len_of_utf8_character(first_byte: u8) -> usize {
    match first_byte.leading_ones() {
        0 => 1,
        len => len as usize,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_match(pattern: &str, name: &str) -> bool {
        matches_any(&[pattern.to_owned()], name)
    }

    #[test]
    fn simple_patterns_match_names_at_any_depth() {
        assert!(is_match("*.jpg", "a/b/photo.jpg"));
        assert!(is_match("photo.???", "photo.jpg"));
        assert!(!is_match("*.jpg", "photo.jpeg"));
    }

    #[test]
    fn matching_a_folder_includes_its_content() {
        assert!(is_match("target", "project/target/debug/app.exe"));
        assert!(is_match("project/target/", "project/target/debug/app.exe"));
        assert!(!is_match("target", "project/target.txt"));
    }

    #[test]
    fn one_star_stays_in_its_folder_and_two_cross_folders() {
        assert!(is_match("src/*.rs", "src/main.rs"));
        assert!(!is_match("src/*.rs", "src/a/main.rs"));
        assert!(is_match("src/**.rs", "src/a/b/main.rs"));
        assert!(is_match("src/**/m*n.rs", "src/a/b/main.rs"));
    }

    #[test]
    fn stars_backtrack() {
        assert!(is_match("*ab*ab", "xabyabzab"));
        assert!(!is_match("*ab*ab", "xabyabz"));
    }

    #[cfg(windows)]
    #[test]
    fn patterns_may_use_backslashes_on_windows() {
        let mut filter = NameFilter::default();
        filter.include("photos\\2026");
        filter.exclude("photos\\2026\\raw");
        assert!(filter.admits("photos/2026/a.jpg"));
        assert!(!filter.admits("photos/2026/raw/a.jpg"));
    }

    #[test]
    fn selected_names_match_exactly_with_their_content() {
        let mut filter = NameFilter::default();
        filter.only(["readme.txt".to_owned(), "src/[a]*/".to_owned()]);
        for selected in ["readme.txt", "src/[a]*", "src/[a]*/", "src/[a]*/x/y"] {
            assert!(filter.admits(selected), "{selected}");
        }
        for other in ["src/readme.txt", "src/[a]b", "src", "readme.txt.bak"] {
            assert!(!filter.admits(other), "{other}");
        }
    }

    #[test]
    fn a_leading_current_folder_changes_nothing() {
        let mut filter = NameFilter::default();
        filter.include("./photos/*.jpg");
        filter.exclude("./photos/secret.jpg");
        for name in ["photos/a.jpg", "./photos/a.jpg"] {
            assert!(filter.admits(name), "{name}");
        }
        for name in ["photos/secret.jpg", "./photos/secret.jpg"] {
            assert!(!filter.admits(name), "{name}");
        }
    }

    #[test]
    fn excluding_wins_over_including() {
        let mut filter = NameFilter::default();
        filter.include("*.txt");
        filter.exclude("secret*");
        assert!(filter.admits("a/note.txt"));
        assert!(!filter.admits("a/secret.txt"));
        assert!(!filter.admits("a/note.md"));
    }

    #[test]
    fn a_question_mark_stands_for_one_whole_character() {
        for (pattern, name) in [("gr?n.txt", "grün.txt"), ("*?.txt", "é.txt"), ("?", "😀")] {
            assert!(is_match(pattern, name), "{pattern}");
        }
        for (pattern, name) in [("??", "é"), ("*??", "é"), ("a?b", "a/b")] {
            assert!(!is_match(pattern, name), "{pattern}");
        }
    }
}
