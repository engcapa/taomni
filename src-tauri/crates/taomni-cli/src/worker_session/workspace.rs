//! A CLI receives only the exact operating system exit result, never a
//! project path, input bytes, executable, command line or output.
use super::{BUILD, PROJECT_BUILD, PROJECT_TEST, TEST, Value, operation, size};

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    size(body, 4)
        && body["action"] == expected["action"]
        && body["operationId"] == expected["operationId"]
        && body["operationId"].as_str().is_some_and(operation)
        && body["exitCode"].as_u64().is_some_and(|code| code <= 255)
        && matches!(
            (body["action"].as_str(), body["recipe"].as_str()),
            (
                Some(BUILD),
                Some("python-bytecode" | "rust-metadata" | "c-object" | "cpp-object")
            ) | (Some(TEST), Some("python-tests" | "node-tests"))
                | (Some(PROJECT_TEST), Some("python-suite" | "node-suite"))
                | (
                    Some(PROJECT_BUILD),
                    Some("python-modules" | "rust-modules" | "c-headers" | "cpp-headers")
                )
        )
}

#[cfg(test)]
mod tests {
    use super::super::{BUILD, PROJECT_BUILD, PROJECT_TEST, TEST, Value, json, valid};

    const ID: &str = "9e641041-6e2b-4bf8-9209-ec5c43f3f835";
    fn command(s: &str) -> Result<(&'static str, Value), (&'static str, String)> {
        let args: Vec<String> = format!("orchestration {s}")
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        crate::parse_subcommand(&args[1], &args)
    }
    #[test]
    fn r141_workspace_cli_cannot_launch_code_or_replace_a_build_with_a_test_report() {
        assert!(
            command(&format!(
                "test-result --operation-id {ID} --lease-stdin --command test"
            ))
            .is_err()
        );
        assert!(
            command(&format!(
                "build-result --operation-id {ID} --lease-stdin --path x"
            ))
            .is_err()
        );
        let test = json!({"action":TEST,"operationId":ID});
        let mut result = json!({"ok":true,"seq":"8","requestId":"r","result":{
            "action":TEST,"operationId":ID,"recipe":"python-tests","exitCode":0}});
        assert!(valid(&test, &result, "r"));
        for bad in [json!(-1), json!(256), json!("0"), json!(true)] {
            result["result"]["exitCode"] = bad;
            assert!(!valid(&test, &result, "r"));
        }
        result["result"]["exitCode"] = json!(1);
        result["result"]["recipe"] = json!("c-object");
        assert!(!valid(&test, &result, "r"));
        result["result"]["action"] = json!(BUILD);
        assert!(!valid(&test, &result, "r"));
        let build = json!({"action":BUILD,"operationId":ID});
        assert!(valid(&build, &result, "r"));
        result["result"]["stdout"] = json!("untrusted");
        assert!(!valid(&build, &result, "r"));
    }

    #[test]
    fn r416_projects_cannot_choose_a_file_or_return_program_output_via_a_worker() {
        for (scope, recipe) in [
            (PROJECT_BUILD, "python-modules"),
            (PROJECT_BUILD, "c-headers"),
            (PROJECT_BUILD, "cpp-headers"),
            (PROJECT_BUILD, "rust-modules"),
            (PROJECT_TEST, "python-suite"),
            (PROJECT_TEST, "node-suite"),
        ] {
            let request = json!({"action":scope,"operationId":ID});
            let mut result = json!({"ok":true,"seq":"9","requestId":"x","result":{
                "action":scope,"operationId":ID,"exitCode":3,"recipe":recipe}});
            assert!(valid(&request, &result, "x"));
            let other = if scope == PROJECT_BUILD {
                PROJECT_TEST
            } else {
                PROJECT_BUILD
            };
            result["result"]["action"] = json!(other);
            assert!(!valid(
                &json!({"action":other,"operationId":ID}),
                &result,
                "x"
            ));
            for prior in [BUILD, TEST] {
                result["result"]["action"] = json!(prior);
                assert!(!valid(
                    &json!({"action":prior,"operationId":ID}),
                    &result,
                    "x"
                ));
            }
            result["result"]["action"] = json!(scope);
            for name in [
                "projectFiles",
                "source",
                "sha256",
                "stderr",
                "projectDigest",
            ] {
                let mut extra = result.clone();
                extra["result"][name] = json!("unreviewed");
                assert!(!valid(&request, &extra, "x"));
            }
        }
        for verb in [
            "build-result",
            "test-result",
            "project-build-result",
            "project-test-result",
        ] {
            assert!(
                command(&format!(
                    "{verb} --operation-id {ID} --lease-stdin --project-files example.py"
                ))
                .is_err()
            );
        }
    }
}
