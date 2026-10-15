// SPDX-License-Identifier: GPL-3.0-or-later
//! Files Shortcuts (spec §11.4, §15.5): a thin feature that reports whether
//! the Nautilus Python extension can run and has said hello.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use async_trait::async_trait;
use serde_json::{json, Map, Value};
use ubikit_core::feature::{Feature, FeatureCtx, InvokeError};

use super::args::invalid;
use crate::desktop::EnvProbe;

pub const ID: &str = "nautilus_cut_paste";
/// The `EXTENSION_VERSION` of data/nautilus/ubikit-nautilus.py this build ships.
pub const EXPECTED_EXTENSION_VERSION: u64 = 1;
const USER_EXTENSION: &str = ".local/share/nautilus-python/extensions/ubikit-nautilus.py";
const SYSTEM_EXTENSION: &str = "/usr/share/nautilus-python/extensions/ubikit-nautilus.py";

pub struct NautilusCutPaste {
    env: Rc<dyn EnvProbe>,
    home: PathBuf,
    python_nautilus: bool,
    extension_file: bool,
    /// The extension said hello during this service session.
    seen: bool,
    outdated: bool,
}

fn installed(yes: bool) -> &'static str {
    if yes {
        "installed"
    } else {
        "missing"
    }
}

impl NautilusCutPaste {
    pub fn new(env: Rc<dyn EnvProbe>, home: PathBuf) -> NautilusCutPaste {
        NautilusCutPaste {
            env,
            home,
            python_nautilus: false,
            extension_file: false,
            seen: false,
            outdated: false,
        }
    }

    fn refresh(&mut self) {
        self.python_nautilus = self.env.python_nautilus();
        self.extension_file =
            self.home.join(USER_EXTENSION).is_file() || Path::new(SYSTEM_EXTENSION).is_file();
    }
}

#[async_trait(?Send)]
impl Feature for NautilusCutPaste {
    fn id(&self) -> &'static str {
        ID
    }

    async fn start(&mut self, _ctx: &FeatureCtx<'_>) -> Result<(), String> {
        self.refresh();
        Ok(())
    }

    async fn stop(&mut self) {}

    async fn invoke(
        &mut self,
        _ctx: &FeatureCtx<'_>,
        action: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        match action {
            "hello" => {
                let version = args
                    .get("version")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| invalid("version"))?;
                self.seen = true;
                self.outdated = version != EXPECTED_EXTENSION_VERSION;
            }
            "refresh" => self.refresh(),
            other => return Err(InvokeError::UnknownAction(other.to_string())),
        }
        Ok(Value::Object(self.state()))
    }

    fn state(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert(
            "python_nautilus".into(),
            json!(installed(self.python_nautilus)),
        );
        m.insert(
            "extension_file".into(),
            json!(installed(self.extension_file)),
        );
        m.insert("extension_seen".into(), json!(self.seen));
        m.insert("extension_outdated".into(), json!(self.outdated));
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    use futures_executor::block_on;
    use serde_json::json;
    use ubikit_core::feature::SettingWrite;
    use ubikit_core::settings::MemoryBackend;

    use crate::desktop::fake::FakeDesktop;

    fn home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ubikit-ncp-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn call(f: &mut NautilusCutPaste, action: &str, args: Value) -> Result<Value, InvokeError> {
        let settings = MemoryBackend::with_defaults();
        let writes = RefCell::new(Vec::<SettingWrite>::new());
        let ctx = FeatureCtx {
            settings: &settings,
            writes: &writes,
        };
        block_on(f.invoke(&ctx, action, args))
    }

    fn start(f: &mut NautilusCutPaste) {
        let settings = MemoryBackend::with_defaults();
        let writes = RefCell::new(Vec::<SettingWrite>::new());
        let ctx = FeatureCtx {
            settings: &settings,
            writes: &writes,
        };
        block_on(f.start(&ctx)).unwrap();
    }

    #[test]
    fn reports_python_nautilus_and_the_extension_file() {
        let fake = FakeDesktop::new();
        let home = home("detect");
        let mut f = NautilusCutPaste::new(fake.clone(), home.clone());
        start(&mut f);
        assert_eq!(
            Value::Object(f.state()),
            json!({"python_nautilus": "missing", "extension_file": "missing",
                   "extension_seen": false, "extension_outdated": false})
        );
        fake.apply(&json!({"op": "desk_env", "python_nautilus": true}))
            .unwrap();
        let file = home.join(".local/share/nautilus-python/extensions/ubikit-nautilus.py");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "# test").unwrap();
        let state = call(&mut f, "refresh", json!({})).unwrap();
        assert_eq!(state["python_nautilus"], "installed");
        assert_eq!(state["extension_file"], "installed");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn hello_marks_the_extension_seen_and_checks_its_version() {
        let fake = FakeDesktop::new();
        let mut f = NautilusCutPaste::new(fake, home("hello"));
        start(&mut f);
        let state = call(
            &mut f,
            "hello",
            json!({"version": EXPECTED_EXTENSION_VERSION}),
        )
        .unwrap();
        assert_eq!(
            (
                state["extension_seen"].clone(),
                state["extension_outdated"].clone()
            ),
            (json!(true), json!(false))
        );
        let state = call(&mut f, "hello", json!({"version": 0})).unwrap();
        assert_eq!(state["extension_outdated"], true);
        assert!(matches!(
            call(&mut f, "hello", json!({})),
            Err(InvokeError::InvalidArgs(_))
        ));
        assert!(matches!(
            call(&mut f, "nope", json!({})),
            Err(InvokeError::UnknownAction(_))
        ));
    }
}
