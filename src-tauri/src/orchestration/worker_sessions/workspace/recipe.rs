//! Only these literal programs, isolated input names and argument lists
//! are eligible. No shell evaluation, environment overrides or extra files.
use super::{Result, Scope, denied};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub(in crate::orchestration::worker_sessions) enum Recipe {
    PythonBytecode,
    CObject,
    CppObject,
    RustMetadata,
    PythonTests,
    NodeTests,
    CppDefinition,
    CppReferences,
    CppRenamePreview,
}
use Recipe::*;

impl Recipe {
    pub(in crate::orchestration::worker_sessions) fn id(self) -> &'static str {
        match self {
            PythonBytecode => "python-bytecode",
            CObject => "c-object",
            CppObject => "cpp-object",
            RustMetadata => "rust-metadata",
            PythonTests => "python-tests",
            NodeTests => "node-tests",
            CppDefinition => "cpp-definition",
            CppReferences => "cpp-references",
            CppRenamePreview => "cpp-rename-preview",
        }
    }
    pub(in crate::orchestration::worker_sessions) fn scope(self) -> Scope {
        match self {
            PythonBytecode | CObject | CppObject | RustMetadata => Scope::Build,
            PythonTests | NodeTests => Scope::Test,
            CppDefinition => Scope::Definition,
            CppReferences => Scope::References,
            CppRenamePreview => Scope::Rename,
        }
    }

    pub(super) fn program(self) -> &'static str {
        match self {
            PythonBytecode | PythonTests => "/usr/bin/python3",
            NodeTests => "/usr/bin/node",
            CObject => "/usr/bin/gcc",
            CppObject => "/usr/bin/g++",
            RustMetadata => "/usr/bin/rustc",
            CppDefinition | CppReferences | CppRenamePreview => super::language::PROGRAM,
        }
    }

    pub(super) fn input(self) -> &'static str {
        match self {
            PythonBytecode => "/review/source.py",
            PythonTests => "/review/test_case.py",
            NodeTests => "/review/case.test.mjs",
            CObject => "/review/source.c",
            CppObject | CppDefinition | CppReferences | CppRenamePreview => "/review/source.cpp",
            RustMetadata => "/review/source.rs",
        }
    }

    pub(super) fn arguments(self) -> Vec<&'static str> {
        match self {
            PythonBytecode => vec![
                "-I",
                "-S",
                "-X",
                "pycache_prefix=/tmp/cache",
                "-m",
                "py_compile",
                self.input(),
            ],
            PythonTests => vec![
                "-I",
                "-B",
                "-S",
                "-m",
                "unittest",
                "discover",
                "-s",
                "/review",
                "-p",
                "test_case.py",
            ],
            NodeTests => vec!["--test", "--test-concurrency=1", self.input()],
            RustMetadata => vec![
                "--edition=2021",
                "--crate-type=lib",
                "--emit=metadata",
                "-o",
                "/tmp/out.rmeta",
                self.input(),
            ],
            CppDefinition | CppReferences | CppRenamePreview => vec![
                "--background-index=0",
                "--enable-config=0",
                "--clang-tidy=0",
                "--pch-storage=memory",
                "--limit-results=0",
                "--offset-encoding=utf-16",
                "--compile-commands-dir=/review",
                "--log=error",
                "-j=1",
            ],
            CObject | CppObject => vec![
                if self == CObject {
                    "-std=c17"
                } else {
                    "-std=c++17"
                },
                "-c",
                self.input(),
                "-o",
                "/tmp/out.o",
            ],
        }
    }

    pub(super) fn accepts(self, path: &str) -> bool {
        !path.is_empty()
            && path.len() <= 512
            && path.split('/').count() <= 16
            && path.split('/').all(|part| {
                (1..=120).contains(&part.len())
                    && part.as_bytes()[0].is_ascii_alphanumeric()
                    && part
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
                    && !part.ends_with('.')
                    && !part.contains("..")
                    && !matches!(
                        part.to_ascii_lowercase().as_str(),
                        "node_modules" | "target" | "vendor" | "secrets"
                    )
            })
            && Path::new(path).extension() == Path::new(self.input()).extension()
    }

    pub(super) fn available(self) -> bool {
        #[cfg(target_os = "linux")]
        {
            super::source::system_program(self.program()).is_ok()
                && super::source::system_program(crate::orchestration::linux_sandbox::BWRAP).is_ok()
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }

    pub(super) fn describe(self) -> Value {
        json!({"recipe":self,"program":self.program(),"args":self.arguments(),"input":self.input(),"action":self.scope().action()})
    }

    pub(super) fn require(self, scope: Scope, path: &str) -> Result<()> {
        if self.scope() != scope || !self.accepts(path) || !self.available() {
            return Err(denied());
        }
        Ok(())
    }
}

pub(in crate::orchestration::worker_sessions) fn recipes(scope: Scope) -> Vec<Value> {
    [
        PythonBytecode,
        CObject,
        CppObject,
        RustMetadata,
        PythonTests,
        NodeTests,
        CppDefinition,
        CppReferences,
        CppRenamePreview,
    ]
    .into_iter()
    .filter(|r| r.scope() == scope && r.available())
    .map(Recipe::describe)
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r141_recipes_never_interpolate_owner_paths_or_enable_shell_commands() {
        for (recipe, name) in [
            (CObject, "code/a.c"),
            (CppObject, "C/a.cpp"),
            (RustMetadata, "src/lib.rs"),
            (PythonBytecode, "build.py"),
            (PythonTests, "test.py"),
            (NodeTests, "a/case.mjs"),
        ] {
            assert!(recipe.accepts(name));
            assert!(recipe.program().starts_with("/usr/bin/"));
            let args = recipe.arguments();
            assert!(!args.contains(&name));
            let ext = Path::new(name).extension().unwrap().to_str().unwrap();
            for p in [
                "",
                ".",
                "..",
                "a/../case",
                ".git/a",
                "/a",
                "-abc",
                "a\\b",
                "x;help",
                "a b",
                "a//b",
                "target/a",
                "secrets/x",
                "meta\nx",
            ] {
                assert!(!recipe.accepts(&format!("{p}.{ext}")), "{p}")
            }
        }
        assert!(!NodeTests.accepts("test.cjs"));
        assert_ne!(PythonTests.scope(), PythonBytecode.scope());
        assert!(serde_json::from_str::<Recipe>(r#""shell""#).is_err());
    }
}
