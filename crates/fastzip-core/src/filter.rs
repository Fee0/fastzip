#[derive(Clone, Debug, Default)]
pub(crate) struct NameFilter {
    include: Vec<String>,
    exclude: Vec<String>,
}

impl NameFilter {
    pub(crate) fn include(&mut self, pattern: impl Into<String>) {
        self.include.push(pattern.into());
    }

    pub(crate) fn exclude(&mut self, pattern: impl Into<String>) {
        self.exclude.push(pattern.into());
    }

    pub(crate) fn admits(&self, name: &str) -> bool {
        !self.excludes(name) && (self.include.is_empty() || matches_any(&self.include, name))
    }

    pub(crate) fn excludes(&self, name: &str) -> bool {
        matches_any(&self.exclude, name)
    }
}

fn matches_any(patterns: &[String], name: &str) -> bool {
    patterns.iter().any(|pattern| {
        let pattern = pattern.trim_end_matches('/');
        let name = name.trim_end_matches('/');
        name_and_parent_folders(name).any(|candidate| {
            if pattern.contains('/') {
                matches(pattern.as_bytes(), candidate.as_bytes())
            } else {
                matches(pattern.as_bytes(), last_component(candidate).as_bytes())
            }
        })
    })
}

fn name_and_parent_folders(name: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(name), |name| {
        name.rsplit_once('/').map(|(parent, _)| parent)
    })
}

fn last_component(name: &str) -> &str {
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
        let is_match = p < pattern.len() && n < name.len() && matches_byte(pattern[p], name[n]);
        if is_match {
            p += 1;
            n += 1;
            continue;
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
        retry.name += 1;
        (p, n) = (retry.pattern, retry.name);
    }
}

fn matches_byte(pattern: u8, name: u8) -> bool {
    match pattern {
        b'?' => name != b'/',
        literal => literal == name,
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

    #[test]
    fn excluding_wins_over_including() {
        let mut filter = NameFilter::default();
        filter.include("*.txt");
        filter.exclude("secret*");
        assert!(filter.admits("a/note.txt"));
        assert!(!filter.admits("a/secret.txt"));
        assert!(!filter.admits("a/note.md"));
    }
}
