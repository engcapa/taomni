//! Only a read-only, scope-approved worker can list its own live result or
//! consume it exactly once. The IPC caller cannot specify a destination.
use super::*;
use crate::orchestration::{
    admission,
    contract::{AuthenticatedPrincipal, OrchestrationRequest, PrincipalRole},
};

pub(in crate::orchestration) fn matches_request(request: &OrchestrationRequest) -> bool {
    request.command == "domain.execute"
        && matches!(
            request.params["action"].as_str(),
            Some(
                "session.list"
                    | "session.get"
                    | PUBLIC_PROFILE
                    | PUBLIC_PROFILES
                    | PUBLIC_DIRECTORY
                    | ACTION
                    | PG_INDEXES
                    | PG_FOREIGN_KEY
                    | PG_STATS
                    | MYSQL
                    | MYSQL_INDEXES
                    | MARIADB
                    | PANWEI
                    | CLICKHOUSE
                    | STARROCKS
                    | TRINO
                    | PRESTO
                    | SQLSERVER
                    | ORACLE
                    | REDIS_KEYS
                    | REDIS_GET
                    | REDIS_COUNTERS
                    | REDIS_HASH_FLAGS
                    | REDIS_SET_MEMBERS
                    | REDIS_PUBLIC_SCORES
                    | HBASE_GET
                    | HBASE_FLAGS
                    | REVISION
                    | SSH_TREE
                    | TUNNEL_HEALTH
                    | SFTP_VERIFY
                    | SFTP_RELEASE
                    | SFTP_TEXT
                    | OBJECT_SIZE
                    | OBJECT_FIELDS
                    | OBJECT_PATHS
                    | OBJECT_VERIFY
                    | OBJECT_LIST
                    | SNAPSHOT
                    | FOLLOW
                    | CHAT
                    | CELLS
                    | CELL_DIFFERENCES
                    | WORD_TABLE
                    | ARCHIVE_MEMBERS
                    | SELECTED_LIST
                    | INCLUDE_GRAPH
                    | NOTE_READ
                    | NOTE_SEARCH
                    | workspace::BUILD
                    | workspace::PROJECT_BUILD
                    | workspace::PROJECT_TEST
                    | workspace::TEST
                    | workspace::DEFINITION
                    | workspace::REFERENCES
                    | workspace::RENAME
                    | workspace::DEBUG
            )
        )
}

impl OrchestrationService {
    pub(in crate::orchestration) fn worker_session_read(
        &self,
        actor: &AuthenticatedPrincipal,
        request: &OrchestrationRequest,
        vault: u64,
    ) -> Result<(u64, Value)> {
        if actor.role != PrincipalRole::Worker
            || actor.audience != "cli"
            || actor.channel != "local-ipc"
        {
            return Err(denied());
        }
        let dispatch = actor.dispatch_id.as_deref().ok_or_else(denied)?;
        let list = request.params == json!({"action":"session.list"});
        let op_id = request.params["operationId"].as_str().unwrap_or_default();
        let get = request.params == json!({"action":"session.get","operationId":op_id});
        if !list && !Uuid::parse_str(op_id).is_ok_and(|u| !u.is_nil() && u.to_string() == op_id) {
            return Err(denied());
        }
        let directory = request.params["view"] == "publicDevelopmentDirectory";
        let page = directory && request.params["action"] == "session.list";
        let op = {
            let s = self.store_guard()?;
            admission::authorize(&s, actor, request)?;
            let caller = crate::orchestration::authority::resolve_bound_caller(&s, actor)?;
            let access = Access::load(self, &s, &caller.task_id, dispatch, vault)?;
            access.worker(actor)?;
            // The generic get remains a status query. Only the exact,
            // explicit projection can consume this dispatch's one decision.
            let mut claim = if access.scope == Scope::PublicProfile {
                json!({"action":"session.get","operationId":op_id,"view":"publicDevelopment"})
            } else if access.scope == Scope::PublicProfiles {
                json!({"action":"session.get","operationId":op_id,"view":"publicDevelopmentNames"})
            } else {
                json!({"action":access.scope.action(),"operationId":op_id})
            };
            let Some(op) = self.worker_sessions.find(dispatch)? else {
                let _gate = self.authority_guard(access.scope.command(), vault)?;
                if list {
                    return Ok((
                        s.watermark_seq().map_err(|_| denied())?,
                        json!({"items":[]}),
                    ));
                }
                return Err(denied());
            };
            op.approval.access.verify_current(access)?;
            if let Some(view) = op.approval.resource.claim_view() {
                claim["view"] = json!(view);
            }
            if !list && !get {
                if op.approval.access.scope == Scope::PublicDirectory {
                    if !directory || (!page && request.params["action"] != "session.get") {
                        return Err(denied());
                    }
                } else if request.params != claim {
                    return Err(denied());
                }
            }
            if !list && op_id != op.id {
                return Err(denied());
            }
            op
        };
        let approval = &op.approval;
        let access = &approval.access;
        let response=approval.while_current(||{
            self.commit_admitted(access.scope.command(),vault,|s|{
                admission::authorize(s,actor,request)?;
                approval.verify(self,s)?;
                approval.access.worker(actor)?;
                let mut data=op.data.lock().map_err(|_|denied())?;
                if op.stop.is_cancelled()||op.expires<=now_ms(){return Err(denied());}
                op.verify_observed_receipt(s,data.as_ref())?;
                #[cfg(target_os="linux")]
                if data.is_some() {
                    op.authentication.check_delivery(&op,s,true)?;
                }
                if list || get {
                    let ready=match data.as_ref(){
                        #[cfg(target_os="linux")]
                        Some(value@Projection::PublicText(body))=>{
                            if body.authorization(&op.id,true).is_some(){
                                op.public_text_current(s,value,true)?;
                                true
                            }else{false}
                        }
                        Some(_)=>access.scope!=Scope::SftpPublicText,
                        None=>false
                    };
                    let state=if ready{"ready"}else{"reading"};
                    let mut item=json!({"operationId":op.id,"action":approval.access.scope.action(),"state":state,"expiresAtMs":op.expires});
                    if let Some(view)=approval.resource.claim_view(){item["view"]=json!(view);}
                    let body=if list{json!({"items":[item]})}else{item};
                    return Ok((s.watermark_seq().map_err(|_|denied())?,body));
                }
                let output=data.as_ref().ok_or_else(denied)?;
                #[cfg(target_os="linux")]
                if access.scope==Scope::PublicDirectory {
                    let Resource::PublicProfile(input)=&approval.resource else{return Err(denied())};
                    let answer=self.with_owner_subscription(input.subscriber(),||{
                        input.deliver_directory(s,&op,output,&request.params)
                    })?;
                    if !page {data.take();}
                    return Ok(answer);
                }
                #[cfg(not(target_os="linux"))]
                if access.scope==Scope::PublicDirectory {return Err(denied());}
                #[cfg(target_os="linux")]
                if access.scope==Scope::SftpPublicText {
                    op.public_text_current(s,output,true)?;
                }
                #[cfg(target_os="linux")]
                if access.scope.worktree_selection() {
                    let input=approval.selected()?;
                    let result=self.with_owner_subscription(input.subscriber(),||{
                        let answer=approval.resource.response(&op.id,output)?;
                        let seq=op.transition(s,"consumed")?;
                        Ok((seq,answer))
                    })?;
                    data.take();
                    return Ok(result);
                }
                #[cfg(target_os="linux")]
                if access.scope==Scope::Debug {
                    approval.debug_bound(&op.id,output)?;
                    let plan=approval.debug_sample()?;
                    let consumed=self.with_owner_subscription(plan.subscriber(),||{
                        plan.recheck()?;
                        let answer=approval.resource.response(&op.id,output)?;
                        let seq=op.transition(s,"consumed")?;
                        Ok((seq,answer))
                    })?;
                    data.take();
                    return Ok(consumed);
                }
                if matches!(access.scope,Scope::WordTable|Scope::ArchiveMembers) {
                    let Resource::Workbook(plan)=&approval.resource else{return Err(denied())};
                    let consumed=self.with_owner_subscription(plan.subscriber(),||{
                        let answer=approval.resource.response(&op.id,output)?;
                        let seq=op.transition(s,"consumed")?;
                        Ok((seq,answer))
                    })?;
                    data.take();
                    return Ok(consumed);
                }
                if access.scope==Scope::TunnelHealth &&
                    !matches!(output, Projection::Health(value) if value.belongs_to(&op)) {
                    return Err(denied());
                }
                if !relation_stats::bound(approval,output) || !mariadb::bound(approval,output)
                    || !panwei::bound(approval,output)
                    || !clickhouse::bound(approval,output)
                    || !starrocks::bound(approval,output)
                    || !trino::bound(approval,output)
                    || !presto::bound(approval,output)
                    || !sqlserver::bound(approval,output)
                    || !oracle::bound(approval,output)
                    || !hbase_flags::bound(approval,output)
                    || !redis::scores::bound(approval,output)
                    || !objects::inspection::bound(approval,&op.id,output)
                    || !objects::paths::bound(approval,output)
                    || !ssh::comparison::bound(approval,&op.id,output) {
                    return Err(denied());
                }
                if access.scope==Scope::PostgresForeignKey &&
                    !matches!(output,Projection::ForeignKey(value) if value.belongs_to(approval)) {
                    return Err(denied());
                }
                if access.scope==Scope::RedisSetMembers &&
                    !matches!(output,Projection::SetMembers(values) if values.belongs_to(approval)) {
                    return Err(denied());
                }
                if let Projection::HashFlags(values)=output && !values.belongs_to(approval) {
                    return Err(denied());
                }
                if let Projection::Counters(values)=output && !values.belongs_to(approval) {
                    return Err(denied());
                }
                #[cfg(target_os = "linux")]
                if let Projection::Release(value) = output && !value.belongs_to(approval) {
                    return Err(denied());
                }
                if let Projection::ObjectFields(values)=output && !values.belongs_to(approval) {
                    return Err(denied());
                }
                let seq=op.transition(s,"consumed")?;
                let answer=approval.resource.response(&op.id,output)?;
                data.take();
                Ok((seq,answer))
            })
        })?;
        if !list && !get && !page {
            op.cancel();
            self.worker_sessions.release(&op);
        }
        #[cfg(target_os = "linux")]
        if access.scope.worktree_selection() {
            return op.release_selected(self, actor, request, response, !list && !get);
        }
        #[cfg(target_os = "linux")]
        if access.scope == Scope::PublicDirectory {
            let Resource::PublicProfile(input) = &approval.resource else {
                return Err(denied());
            };
            // Do not invert the review, store, authority and subscription order.
            // A lost response after durable release is never replayable.
            return approval.while_current(|| {
                let store = self.store_guard()?;
                admission::authorize(&store, actor, request)?;
                access.verify(self, &store)?;
                access.worker(actor)?;
                let consumed = !(list || get || page);
                if !consumed && op.stop.is_cancelled() {
                    return Err(denied());
                }
                input.verify_with_state(self, &store, access, consumed)?;
                let _guard = self.authority_guard(access.scope.command(), vault)?;
                self.with_owner_subscription(input.subscriber(), || Ok(response))
            });
        }
        let _guard = self.authority_guard(access.scope.command(), vault)?;
        #[cfg(target_os = "linux")]
        if access.scope == Scope::Debug {
            approval.debug_sample()?.verify_owner(self)?;
        }
        if matches!(
            access.scope,
            Scope::HbaseFlags | Scope::ObjectPaths | Scope::RedisPublicScores | Scope::SshTree
        ) {
            // Never release even a ready response to a replacement owner.
            // A consumed result lost at this boundary cannot be replayed.
            let grant = approval
                .remote()
                .map_err(|_| denied())?
                .selection_grant
                .as_ref()
                .ok_or_else(denied)?;
            if !grant.belongs_to(access.scope, &op.id) {
                return Err(denied());
            }
            return self.with_owner_subscription(grant.subscriber(), || Ok(response));
        }
        if matches!(access.scope, Scope::WordTable | Scope::ArchiveMembers) {
            let Resource::Workbook(input) = &approval.resource else {
                return Err(denied());
            };
            input.check()?;
            return self.with_owner_subscription(input.subscriber(), || Ok(response));
        }
        Ok(response)
    }
}
