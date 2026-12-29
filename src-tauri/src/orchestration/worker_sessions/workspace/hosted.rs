//! Hosted Linux only. This runs the installed Python and bubblewrap in a
//! disposable linked worktree fixture via the actual application endpoint.
use super::*;
use std::{sync::atomic::Ordering, time::Duration};
use tokio::time::{sleep, timeout};

async fn command(f: &Fixture, cmd: Value) -> sessions::Result<Value> {
    sessions::execute_workspace(f.owner.clone(), "main", f.request(cmd)).await
}

async fn start(f: &Fixture, recipe: Recipe) -> String {
    let request = json!({"type":"inspect","recipe":recipe,"relativePath":INPUT});
    let inspected = command(f, request).await.unwrap();
    assert_eq!(inspected["target"]["recipe"], recipe.id());
    let start = json!({"type":"start","review":inspected["review"],"confirmed":true});
    let response = command(f, start.clone()).await.unwrap();
    assert_eq!(response["status"], "started");
    assert!(command(f, start).await.is_err());
    response["operationId"].as_str().unwrap().to_owned()
}

async fn completed(recipe: Recipe, code: &str, exit: u8) {
    let f = Fixture::new(recipe.scope());
    let path = f.tree.join(INPUT);
    let marker = f.tree.join("adjacent.txt");
    fs::write(&marker, "unmounted").unwrap();
    fs::write(&path, code).unwrap();
    let id = start(&f, recipe).await;
    timeout(Duration::from_secs(40), async {
        loop {
            let history = command(&f, json!({"type":"history"})).await.unwrap();
            let row = &history["items"][0];
            assert_eq!(row["operationId"], id);
            assert!(!history.to_string().contains(INPUT));
            if row["state"] == "ready" {
                assert_eq!(row["exitCode"], exit);
                break;
            }
            assert_eq!(row["state"], "reading");
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("missing sandbox exit receipt");
    let args = json!({"action":recipe.scope().action(),"operationId":id});
    let received = f.invoke(args.clone());
    assert_eq!(
        received.result.unwrap(),
        json!({
            "action":recipe.scope().action(),"operationId":id,"recipe":recipe,"exitCode":exit
        })
    );
    assert!(!f.invoke(args).ok);
    assert_eq!(fs::read_to_string(&path).unwrap(), code);
    assert_eq!(fs::read_to_string(&marker).unwrap(), "unmounted");
    assert_eq!(fs::read_dir(&f.tree).unwrap().count(), 3);
}

async fn stop_running(lock: bool) {
    let f = Fixture::new(Scope::Test);
    fs::write(f.tree.join(INPUT), "import time\ntime.sleep(120)\n").unwrap();
    let id = start(&f, Recipe::PythonTests).await;
    // The only monitored PID comes from this invocation's private status
    // descriptor. Wait for the namespace to exist before interrupting.
    let pid = timeout(Duration::from_secs(15), async {
        loop {
            let pid = f
                .owner
                .worker_sessions
                .observed_workspace_child
                .load(Ordering::SeqCst);
            if pid > 1 {
                return pid;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("no workspace child");
    let process = PathBuf::from(format!("/proc/{pid}"));
    sleep(Duration::from_millis(350)).await;
    assert!(process.try_exists().unwrap());
    if lock {
        f.owner.on_vault_locked(now_ms()).unwrap();
        assert!(command(&f, json!({"type":"history"})).await.is_err());
    } else {
        let stop = command(&f, json!({"type":"cancel","operationId":id}))
            .await
            .unwrap();
        assert_eq!(stop["status"], "cancelling");
    }
    timeout(Duration::from_secs(6), async {
        loop {
            let rows = sessions::receipts::jobs(&f.owner.store_guard().unwrap(), &f.task).unwrap();
            assert_eq!(rows[0]["operationId"], id);
            assert!(rows[0]["exitCode"].is_null());
            if rows[0]["state"] == "unconfirmed" && !process.try_exists().unwrap() {
                break;
            }
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("child did not exit or stop result was overstated");
    assert!(
        !f.invoke(json!({"action":"workspace.test","operationId":id}))
            .ok
    );
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux only, requires real user namespaces and installed Python"]
async fn orchestration_native_workspace_single_file_isolation_and_exit() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let isolation = r#"import os, pathlib, socket, unittest
class Isolated(unittest.TestCase):
    def test_isolation(self):
        self.assertEqual(os.listdir('/review'), ['test_case.py'])
        self.assertEqual(os.getcwd(), '/review')
        self.assertEqual(os.environ['HOME'], '/tmp')
        self.assertNotIn('GITHUB_ACTIONS', os.environ)
        self.assertFalse(os.path.exists('/etc/hosts'))
        self.assertFalse(os.path.exists('/usr/local'))
        self.assertEqual([dev for _,dev in socket.if_nameindex()], ['lo'])
        with self.assertRaises(OSError):
            pathlib.Path(__file__).write_text('changed')
        with self.assertRaises(OSError):
            pathlib.Path('/review/another').touch()
        pathlib.Path('/tmp/private').write_text('ok')
        print('not-for-transport')
"#;
    completed(Recipe::PythonBytecode, CODE, 0).await;
    completed(Recipe::PythonTests, isolation, 0).await;
    completed(Recipe::PythonTests, &CODE.replace("1,1", "1,2"), 1).await;
    stop_running(false).await;
    stop_running(true).await;
}

async fn project(recipe: Recipe, entry: &str, code: &str, extra: &[(&str, &str)], exit: u8) {
    let f = Fixture::new(recipe.scope());
    let root = f.tree.join("src");
    fs::create_dir(&root).unwrap();
    fs::write(root.join(entry), code).unwrap();
    fs::write(root.join("unreviewed.py"), "this cannot compile!\n").unwrap();
    for (name, body) in extra {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }
    let names = extra.iter().map(|(path, _)| *path).collect::<Vec<_>>();
    let p = command(
        &f,
        json!({"type":"inspect","recipe":recipe,
        "relativePath":format!("src/{entry}"),"projectFiles":names}),
    )
    .await
    .unwrap();
    assert_eq!(
        p["target"]["project"]["files"].as_array().unwrap().len(),
        extra.len()
    );
    let decision = json!({"type":"start","confirmed":true,"review":p["review"],
        "projectDigest":p["target"]["project"]["sha256"]});
    let started = command(&f, decision.clone()).await.unwrap();
    assert_eq!(started["status"], "started");
    assert_eq!(started["projectDigest"], p["target"]["project"]["sha256"]);
    assert!(command(&f, decision).await.is_err());
    let id = &started["operationId"];
    timeout(Duration::from_secs(40), async {
        loop {
            let history = command(&f, json!({"type":"history"})).await.unwrap();
            let row = &history["items"][0];
            assert_eq!(&row["operationId"], id);
            assert_eq!(row["recipe"], recipe.id());
            assert!(!history.to_string().contains(entry));
            if row["state"] == "ready" {
                assert_eq!(row["exitCode"], exit);
                break;
            }
            assert_eq!(row["state"], "reading");
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("missing project exit proof");
    let read = json!({"action":recipe.scope().action(),"operationId":id});
    assert_eq!(
        f.invoke(read.clone()).result.unwrap(),
        json!({"operationId":id,"action":recipe.scope().action(),"recipe":recipe,"exitCode":exit})
    );
    assert!(!f.invoke(read).ok);
    for (name, body) in extra {
        assert_eq!(fs::read_to_string(root.join(name)).unwrap(), *body);
    }
    assert_eq!(fs::read_to_string(root.join(entry)).unwrap(), code);
    assert!(!root.join("__pycache__").exists());
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux only, requires system tools, real namespaces and disposable project files"]
async fn orchestration_native_workspace_project_isolation_and_exit() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let modules = [
        ("pkg/__init__.py", "# example\n"),
        ("pkg/add.py", "def total(): return 42\n"),
    ];
    let test = r#"import os, pathlib, unittest, socket
from pkg.add import total
class Checked(unittest.TestCase):
    def test_value(self):
        self.assertEqual(total(), 42)
        self.assertEqual(sorted(os.listdir('/review')), ['pkg','test_case.py'])
        self.assertEqual(sorted(os.listdir('/review/pkg')), ['__init__.py','add.py'])
        self.assertFalse(os.path.exists('/review/unreviewed.py'))
        self.assertEqual([dev for _,dev in socket.if_nameindex()], ['lo'])
        with self.assertRaises(OSError):
            pathlib.Path('/review/pkg/add.py').write_text('changed')
        with self.assertRaises(OSError):
            pathlib.Path('/review/pkg/extra.py').touch()
"#;
    project(Recipe::PythonSuite, "check.py", test, &modules, 0).await;
    project(
        Recipe::PythonSuite,
        "check.py",
        &test.replace("total(), 42", "total(), 99"),
        &modules,
        1,
    )
    .await;
    project(Recipe::PythonModules, "module.py", test, &modules, 0).await;
    project(
        Recipe::PythonModules,
        "module.py",
        test,
        &[("invalid.py", "def bad(")],
        1,
    )
    .await;
    project(
        Recipe::CHeaders,
        "source.c",
        "#include \"inc/test.h\"\nint f(void){return N;}\n",
        &[("inc/test.h", "#define N 42\n")],
        0,
    )
    .await;
    project(
        Recipe::CppHeaders,
        "entry.cpp",
        "#include \"test.hpp\"\nint main(){return N;}\n",
        &[("test.hpp", "constexpr int N = 0;\n")],
        0,
    )
    .await;
    project(
        Recipe::NodeSuite,
        "check.mjs",
        "import { n } from './sum.mjs'; if (n !== 42) throw Error();",
        &[("sum.mjs", "export const n = 42;")],
        0,
    )
    .await;
    project(
        Recipe::RustModules,
        "root.rs",
        "mod sub; pub fn read() -> i32 {sub::value()}",
        &[("sub.rs", "pub fn value() -> i32 {42}")],
        0,
    )
    .await;
}
