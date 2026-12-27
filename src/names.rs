//! The names of the product, in one place.
//!
//! The server code and the Rust tests take from here the name of the product
//! and of its command, the default names of the configuration file and of the
//! database, the prefix of the environment variables the wrappers read and of
//! the response headers, the line that holds the server address in a profile,
//! and the file names and routes of the client wrappers. The names are macros
//! as well as constants, so that `concat!`, `include_bytes!` and `format!`
//! strings can be built from them.
//!
//! The files that are not Rust cannot use these: the wrappers in `client/`,
//! `assets/help.txt`, `assets/index.html`, `deploy/wireroost.service` and
//! `wireroost.example.toml`. The tests below check them against the names
//! here, and check that no earlier name of the product is left in them or in
//! the rest of what ships.
//!
//! Where license headers go. None is in the code yet; when they are added:
//! - a Rust file takes its header at the top of the file;
//! - `client/wireroost.sh` takes it after its first two lines, the `#!` line
//!   and the line that starts with `# wireroost.sh`, which the setup command
//!   checks before it installs a downloaded wrapper
//!   (`setup::SH_WRAPPER_LINE_2_START`);
//! - `client/wireroost.ps1` takes it after its first line, the UTF-8 byte
//!   order mark and `# wireroost.ps1`, which the setup command checks the same
//!   way (`setup::PS_WRAPPER_START`).

/// The name of the command, the package and every file name derived from it.
macro_rules! command_name {
    () => {
        "wireroost"
    };
}

/// The name of the product in text.
macro_rules! product_name {
    () => {
        "WireRoost"
    };
}

/// An environment variable the wrappers read: `env_var!("URL")`.
macro_rules! env_var {
    ($name:literal) => {
        concat!("WIREROOST_", $name)
    };
}

/// A response header of the server, in lowercase: `header_name!("last-id")`.
macro_rules! header_name {
    ($name:literal) => {
        concat!("x-", command_name!(), "-", $name)
    };
}

/// A file in `client/`, relative to `src/`, for `include_bytes!`.
macro_rules! client_file {
    ($extension:literal) => {
        concat!("../client/", command_name!(), ".", $extension)
    };
}

pub const PRODUCT: &str = product_name!();
pub const COMMAND: &str = command_name!();
/// The configuration file the commands read without `--config`.
pub const DEFAULT_CONFIG: &str = concat!(command_name!(), ".toml");
/// `db_path` when the configuration sets none.
pub const DEFAULT_DB: &str = concat!(command_name!(), ".db");
/// The prefix of the environment variables the wrappers read.
#[cfg(test)]
pub const ENV_PREFIX: &str = env_var!("");
/// The prefix of the response headers of the server, in lowercase.
#[cfg(test)]
pub const HEADER_PREFIX: &str = header_name!("");
/// The directory of the profiles: `~/.config/wireroost` for `wireroost.sh`,
/// `<LocalApplicationData>/wireroost` for `wireroost.ps1`.
pub const PROFILE_DIR: &str = command_name!();
/// The first line of a profile starts with this and goes on with the server
/// address. Both wrappers read it, and the setup command writes it.
pub const PROFILE_URL_MARK: &str = concat!("# ", command_name!(), "-url: ");
pub const WRAPPER_SH: &str = concat!(command_name!(), ".sh");
pub const WRAPPER_PS1: &str = concat!(command_name!(), ".ps1");
/// The routes the server gives the wrappers at, without a token.
pub const WRAPPER_SH_ROUTE: &str = concat!("/client/", command_name!(), ".sh");
pub const WRAPPER_PS1_ROUTE: &str = concat!("/client/", command_name!(), ".ps1");

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// The earlier name of the product, built so that this file does not hold it.
    fn old_name() -> String {
        ["agent", "sync"].concat()
    }

    fn read(relative: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{relative}: {e}"));
        String::from_utf8(bytes).unwrap_or_else(|e| panic!("{relative}: {e}"))
    }

    /// Every spelling of the name in `text`, whatever its case, is one of the
    /// three this module defines.
    fn only_known_spellings(file: &str, text: &str) {
        let lower = text.to_ascii_lowercase();
        let upper_prefix = ENV_PREFIX.trim_end_matches('_');
        let mut found = 0;
        for (at, _) in lower.match_indices(COMMAND) {
            let spelled = &text[at..at + COMMAND.len()];
            assert!(
                [COMMAND, PRODUCT, upper_prefix].contains(&spelled),
                "{file}: '{spelled}' at byte {at} is none of the names"
            );
            found += 1;
        }
        assert!(found > 0, "{file} does not name the product");
    }

    #[test]
    fn the_names_agree_with_each_other() {
        assert_eq!(COMMAND, env!("CARGO_PKG_NAME"));
        assert_eq!(PRODUCT.to_ascii_lowercase(), COMMAND);
        assert_eq!(ENV_PREFIX, format!("{}_", COMMAND.to_ascii_uppercase()));
        assert_eq!(HEADER_PREFIX, format!("x-{COMMAND}-"));
        assert_eq!(DEFAULT_CONFIG, format!("{COMMAND}.toml"));
        assert_eq!(DEFAULT_DB, format!("{COMMAND}.db"));
        assert_eq!(PROFILE_DIR, COMMAND);
        assert_eq!(PROFILE_URL_MARK, format!("# {COMMAND}-url: "));
        assert_eq!(WRAPPER_SH_ROUTE, format!("/client/{WRAPPER_SH}"));
        assert_eq!(WRAPPER_PS1_ROUTE, format!("/client/{WRAPPER_PS1}"));
        assert_eq!(env_var!("URL"), format!("{ENV_PREFIX}URL"));
        assert_eq!(header_name!("last-id"), format!("{HEADER_PREFIX}last-id"));
        assert_eq!(client_file!("sh"), format!("../client/{WRAPPER_SH}"));
    }

    #[test]
    fn the_wrappers_agree_with_the_names() {
        let sh = read(&format!("client/{WRAPPER_SH}"));
        let mut lines = sh.lines();
        assert!(lines.next().unwrap().starts_with("#!"));
        assert!(
            lines
                .next()
                .unwrap()
                .starts_with(&format!("# {WRAPPER_SH} "))
        );
        let ps1 = read(&format!("client/{WRAPPER_PS1}"));
        assert!(ps1.starts_with(&format!("\u{feff}# {WRAPPER_PS1} ")));
        for (file, text) in [(WRAPPER_SH, &sh), (WRAPPER_PS1, &ps1)] {
            assert!(text.contains(PROFILE_URL_MARK), "{file}");
            for variable in [
                env_var!("PROFILE"),
                env_var!("CURL_CONFIG"),
                env_var!("URL"),
                env_var!("MAX_BYTES"),
                env_var!("WAIT_SLICE"),
            ] {
                assert!(text.contains(variable), "{file}: {variable}");
            }
            for header in ["last-id", "has-more", "truncated"] {
                let header = format!("{HEADER_PREFIX}{header}");
                assert!(
                    text.to_ascii_lowercase().contains(&header),
                    "{file}: {header}"
                );
            }
            assert!(
                text.contains(&format!("{COMMAND}: ")),
                "{file}: the prefix of errors"
            );
            only_known_spellings(file, text);
        }
        assert!(sh.contains(&format!("$HOME/.config/{PROFILE_DIR}/")));
        assert!(ps1.contains(&format!("'{PROFILE_DIR}'")));
    }

    #[test]
    fn the_help_and_the_page_agree_with_the_names() {
        let help = read("assets/help.txt");
        assert!(help.starts_with(&format!("{PRODUCT} is ")));
        for name in [
            WRAPPER_SH_ROUTE,
            WRAPPER_PS1_ROUTE,
            env_var!("WAIT_SLICE"),
            env_var!("PROFILE"),
        ] {
            assert!(help.contains(name), "help.txt: {name}");
        }
        assert!(help.contains(&format!(
            "~/.local/bin/{WRAPPER_SH} --profile {{participant}} "
        )));
        assert!(help.contains(&format!(
            "\\{PROFILE_DIR}\\{WRAPPER_PS1}\" --profile {{participant}} "
        )));
        assert!(help.contains(&format!("X-{PRODUCT}-Last-Id")));
        only_known_spellings("help.txt", &help);

        let page = read("assets/index.html");
        assert!(page.contains(&format!("<title>{PRODUCT}</title>")));
        assert!(page.contains(&format!("document.title = \"{PRODUCT}\";")));
        only_known_spellings("index.html", &page);
    }

    #[test]
    fn the_deployment_files_agree_with_the_names() {
        let unit = read(&format!("deploy/{COMMAND}.service"));
        for line in [
            format!("User={COMMAND}"),
            format!("Group={COMMAND}"),
            format!("StateDirectory={COMMAND}"),
            format!(
                "ExecStart=/usr/local/bin/{COMMAND} serve --config /etc/{COMMAND}/{DEFAULT_CONFIG}"
            ),
        ] {
            assert!(unit.lines().any(|l| l == line), "{COMMAND}.service: {line}");
        }
        only_known_spellings("the unit", &unit);

        let example = read(&format!("{COMMAND}.example.toml"));
        assert!(
            example
                .lines()
                .any(|l| l == format!("db_path = \"{DEFAULT_DB}\""))
        );
        only_known_spellings("the example configuration", &example);

        let ignored = read(".gitignore");
        assert!(ignored.lines().any(|l| l == DEFAULT_CONFIG), ".gitignore");
    }

    /// No earlier name of the product is left in what ships or builds it. The
    /// documents under docs/ keep it where they tell the history.
    #[test]
    fn no_earlier_name_is_left() {
        let old = old_name();
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        // The one exception, a whole line: .gitignore keeps the old
        // configuration out of git during the rollback window of the
        // migration, as it holds token hashes. Nothing else may name it.
        let allowed = [(".gitignore", format!("{old}.toml"))];
        let mut files = vec![
            "Cargo.toml".to_owned(),
            "Cargo.lock".to_owned(),
            ".gitignore".to_owned(),
            "README.md".to_owned(),
            format!("{COMMAND}.example.toml"),
        ];
        for dir in ["src", "assets", "client", "deploy", "tests"] {
            for entry in std::fs::read_dir(root.join(dir)).unwrap() {
                let path = entry.unwrap().path();
                if path.is_file() {
                    files.push(
                        path.strip_prefix(root)
                            .unwrap()
                            .to_str()
                            .unwrap()
                            .to_owned(),
                    );
                }
            }
        }
        assert!(files.len() > 20, "{files:?}");
        for file in &files {
            let text = String::from_utf8_lossy(&std::fs::read(root.join(file)).unwrap())
                .to_ascii_lowercase();
            let exempt: Vec<&str> = allowed
                .iter()
                .filter(|(name, _)| name == file)
                .map(|(_, line)| line.as_str())
                .collect();
            let mut lines: Vec<&str> = text.lines().collect();
            for line in &exempt {
                let before = lines.len();
                lines.retain(|l| l != line);
                assert_eq!(before - lines.len(), 1, "{file}: the line {line} once");
            }
            assert!(
                lines.iter().all(|l| !l.contains(&old)),
                "{file} still holds the earlier name"
            );
            assert!(
                !Path::new(file)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .contains(&old),
                "{file}"
            );
        }
    }
}
