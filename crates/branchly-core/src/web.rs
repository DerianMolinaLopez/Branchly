//! Web pages of the hosting service of a remote.
//!
//! Only builds addresses: opening them is up to the user's browser, so
//! Branchly itself still makes no connections.

use crate::domain::Forge;

/// The hosting service of a remote URL, if it is a known one.
pub fn forge(remote_url: &str) -> Option<Forge> {
    Site::parse(remote_url).map(|site| site.forge)
}

/// The web address of a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    forge: Forge,
    /// Without a trailing slash, e.g. `https://github.com/owner/repo`.
    base: String,
}

impl Site {
    /// Understands `https://`, `ssh://` and `git@host:path` remotes. User names
    /// and tokens embedded in the URL are dropped.
    pub fn parse(remote_url: &str) -> Option<Self> {
        let url = remote_url.trim();
        let (scheme, host, path) = match url.split_once("://") {
            Some((scheme, rest)) => {
                let (authority, path) = rest.split_once('/')?;
                let host = authority.rsplit('@').next()?;
                match scheme {
                    "https" | "http" => (scheme, host, path),
                    // The port of the SSH server says nothing about the web.
                    "ssh" | "git" => ("https", host.split(':').next()?, path),
                    _ => return None,
                }
            }
            None => {
                let (authority, path) = url.split_once(':')?;
                ("https", authority.rsplit('@').next()?, path)
            }
        };
        let host = host.to_ascii_lowercase();
        let valid_host = !host.is_empty()
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'));
        let path = path.trim_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        if !valid_host || !path.contains('/') {
            return None;
        }

        let (forge, public) = [
            ("github", Forge::GitHub, "github.com"),
            ("gitlab", Forge::GitLab, "gitlab.com"),
            ("bitbucket", Forge::Bitbucket, "bitbucket.org"),
        ]
        .into_iter()
        .find(|(word, ..)| host.contains(word))
        .map(|(_, forge, public)| (forge, public))?;
        // `github-work` is an alias from ~/.ssh/config, and `ssh.github.com`
        // only serves SSH over the HTTPS port.
        let host = if !host.contains('.') || host == format!("ssh.{public}") {
            public.to_owned()
        } else {
            host
        };
        Some(Self {
            forge,
            base: format!("{scheme}://{host}/{}", encode(path)),
        })
    }

    pub fn branch(&self, name: &str) -> String {
        let name = encode(name);
        match self.forge {
            Forge::GitHub => format!("{}/tree/{name}", self.base),
            Forge::GitLab => format!("{}/-/tree/{name}", self.base),
            Forge::Bitbucket => format!("{}/branch/{name}", self.base),
        }
    }

    pub fn commit(&self, sha: &str) -> String {
        match self.forge {
            Forge::GitHub => format!("{}/commit/{sha}", self.base),
            Forge::GitLab => format!("{}/-/commit/{sha}", self.base),
            Forge::Bitbucket => format!("{}/commits/{sha}", self.base),
        }
    }

    /// The form to propose merging `branch`; the site picks the destination.
    pub fn new_pull_request(&self, branch: &str) -> String {
        let branch = encode(branch);
        match self.forge {
            Forge::GitHub => format!("{}/compare/{branch}?expand=1", self.base),
            Forge::GitLab => format!(
                "{}/-/merge_requests/new?merge_request%5Bsource_branch%5D={branch}",
                self.base
            ),
            Forge::Bitbucket => format!("{}/pull-requests/new?source={branch}", self.base),
        }
    }
}

/// Percent-encodes everything but unreserved characters and `/`.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_the_usual_remote_urls() {
        for url in [
            "https://github.com/ana/app.git",
            "https://github.com/ana/app",
            "https://github.com/ana/app/",
            "https://ana:ghp_secret@github.com/ana/app.git",
            "git@github.com:ana/app.git",
            "ssh://git@github.com:22/ana/app.git",
            "ssh://git@ssh.github.com:443/ana/app.git",
            "git@github-work:ana/app.git",
        ] {
            let site = Site::parse(url).unwrap_or_else(|| panic!("{url}"));
            assert_eq!(site.commit("abc"), "https://github.com/ana/app/commit/abc");
        }
    }

    #[test]
    fn keeps_self_hosted_servers_and_nested_groups() {
        let site = Site::parse("https://gitlab.example.com:8443/team/sub/app.git").unwrap();
        assert_eq!(
            site.branch("feature/x"),
            "https://gitlab.example.com:8443/team/sub/app/-/tree/feature/x"
        );
    }

    #[test]
    fn rejects_what_it_does_not_know() {
        for url in [
            "/srv/git/github/app.git",
            "file:///srv/github/app.git",
            "C:\\repos\\github\\app",
            "https://example.com/ana/app.git",
            "https://github.com/ana",
            "",
        ] {
            assert_eq!(Site::parse(url), None, "{url}");
        }
    }

    #[test]
    fn escapes_branch_names() {
        let site = Site::parse("git@github.com:ana/app.git").unwrap();
        assert_eq!(
            site.new_pull_request("fix/a#1&b?ñ"),
            "https://github.com/ana/app/compare/fix/a%231%26b%3F%C3%B1?expand=1"
        );
    }
}
