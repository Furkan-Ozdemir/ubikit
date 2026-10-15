// SPDX-License-Identifier: GPL-3.0-or-later
//! Command-line requests, forwarded to the running instance by GApplication.

use std::path::PathBuf;

#[derive(Debug, PartialEq, Eq)]
pub enum Request {
    Wizard,
    Page(String),
    /// `--install-package=<path>`: the "Install package" window (spec §12.3).
    InstallPackage(PathBuf),
}

impl Request {
    pub fn parse(args: &[String]) -> Request {
        let mut request = Request::Page("hub".into());
        for arg in args {
            if arg == "--wizard" {
                return Request::Wizard;
            }
            if let Some(page) = arg.strip_prefix("--page=") {
                if !page.is_empty() && !matches!(request, Request::InstallPackage(_)) {
                    request = Request::Page(page.to_string());
                }
            }
            if let Some(path) = arg.strip_prefix("--install-package=") {
                if !path.is_empty() {
                    request = Request::InstallPackage(PathBuf::from(path));
                }
            }
        }
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_pages_and_wizard() {
        assert_eq!(Request::parse(&args(&[])), Request::Page("hub".into()));
        assert_eq!(
            Request::parse(&args(&["--page=keep_awake"])),
            Request::Page("keep_awake".into())
        );
        assert_eq!(
            Request::parse(&args(&["--page="])),
            Request::Page("hub".into())
        );
        assert_eq!(Request::parse(&args(&["--wizard"])), Request::Wizard);
        assert_eq!(
            Request::parse(&args(&["--page=general", "--wizard"])),
            Request::Wizard
        );
    }

    #[test]
    fn parses_install_package_requests() {
        assert_eq!(
            Request::parse(&args(&["--install-package=/home/u/Downloads/x.deb"])),
            Request::InstallPackage(std::path::PathBuf::from("/home/u/Downloads/x.deb"))
        );
        assert_eq!(
            Request::parse(&args(&["--install-package="])),
            Request::Page("hub".into())
        );
        assert_eq!(
            Request::parse(&args(&[
                "--page=general",
                "--install-package=/tmp/a b.AppImage"
            ])),
            Request::InstallPackage(std::path::PathBuf::from("/tmp/a b.AppImage"))
        );
        assert_eq!(
            Request::parse(&args(&["--install-package=/tmp/x.deb", "--wizard"])),
            Request::Wizard
        );
    }
}
