//! Commands whose only transport is the scoped worker session channel.
pub(crate) fn supports(command: &str) -> bool {
    matches!(
        command,
        "session-list"
            | "session-get"
            | "postgres-describe"
            | "postgres-indexes"
            | "mysql-indexes"
            | "mysql-describe"
            | "browser-follow"
            | "browser-snapshot"
            | "local-chat-result"
            | "notes-search"
            | "notes-read"
            | "ssh-revision"
            | "sftp-verify"
            | "object-size"
            | "object-verify"
            | "object-fields"
            | "object-list"
            | "redis-list-keys"
            | "redis-flag"
            | "redis-counters"
            | "hbase-flag"
            | "build-result"
            | "test-result"
            | "project-build-result"
            | "project-test-result"
            | "definition-result"
            | "references-result"
            | "rename-preview"
    )
}
