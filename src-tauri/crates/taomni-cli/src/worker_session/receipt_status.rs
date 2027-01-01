//! Only live opaque operation metadata belongs in session.list/get.
use super::*;

pub(super) fn status(item: &Value) -> bool {
    let paired = item.get("view").is_some();
    (!paired
        || debug_steps::status(item)
        || (item["view"] == ssh_tree::SUBTREE
            && item["action"] == SSH_TREE
            && item["operationId"].as_str().is_some_and(debug::id))
        || (item["view"] == "publicRename"
            && item["action"] == RENAME
            && item["operationId"].as_str().is_some_and(debug::id))
        || (matches!(
            item["view"].as_str(),
            Some("publicHeader" | "publicHeaders")
        ) && matches!(item["action"].as_str(), Some(DEFINITION | REFERENCES))))
        && size(item, if paired { 5 } else { 4 })
        && item["operationId"].as_str().is_some_and(operation)
        && (!matches!(
            item["action"].as_str(),
            Some(selected_list::ACTION | include_graph::ACTION | scores::ACTION)
        ) || item["operationId"].as_str().is_some_and(differences::id))
        && matches!(
            item["action"].as_str(),
            Some(
                DESCRIBE
                    | PG_INDEXES
                    | foreign_key::ACTION
                    | relation_stats::ACTION
                    | MYSQL_INDEXES
                    | mariadb::ACTION
                    | panwei::ACTION
                    | clickhouse::ACTION
                    | starrocks::ACTION
                    | trino::ACTION
                    | presto::ACTION
                    | sqlserver::ACTION
                    | oracle::ACTION
                    | hbase_flags::ACTION
                    | MYSQL
                    | KEYS
                    | FLAG
                    | COUNTERS
                    | HASH_FLAGS
                    | SET_MEMBERS
                    | scores::ACTION
                    | HBASE
                    | BUILD
                    | TEST
                    | PROJECT_BUILD
                    | PROJECT_TEST
                    | debug::ACTION
                    | DEFINITION
                    | REFERENCES
                    | RENAME
                    | REVISION
                    | SSH_TREE
                    | TUNNEL_HEALTH
                    | VERIFY
                    | RELEASE
                    | PUBLIC_TEXT
                    | public_name::ACTION
                    | public_names::ACTION
                    | directory::ACTION
                    | OBJECT_SIZE
                    | OBJECT_VERIFY
                    | OBJECT_FIELDS
                    | object_paths::ACTION
                    | CELLS
                    | differences::ACTION
                    | word_table::ACTION
                    | archive_members::ACTION
                    | selected_list::ACTION
                    | include_graph::ACTION
                    | NOTE_READ
                    | NOTE_SEARCH
                    | CHAT
                    | FOLLOW
                    | SNAPSHOT
                    | OBJECT_LIST
            )
        )
        && matches!(item["state"].as_str(), Some("reading" | "ready"))
        && item["expiresAtMs"]
            .as_u64()
            .is_some_and(|t| t > 0 && t <= 9_007_199_254_740_991)
}
