use super::*;
use crate::browser::{
    local::project::{Authority, Row},
    service::scopes::projects::Subject,
};
use std::sync::{Arc, OnceLock};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogResult};
#[tauri::command]
pub async fn browser_project_list(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<Vec<Row>, BrowserError> {
    let owner = trusted_shell(&app, &window)?;
    run(app, move |_, s| {
        let r = &s.core.browser;
        r.sync_generation();
        r.project_rows(&owner)
    })
    .await
}
#[tauri::command]
pub async fn browser_project_revoke(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
) -> Result<(), BrowserError> {
    let owner = trusted_shell(&app, &window)?;
    run(app, move |_, s| {
        let r = &s.core.browser;
        r.sync_generation();
        r.revoke_project(&owner, &id)
    })
    .await
}
#[tauri::command]
pub async fn browser_project_pick(
    app: AppHandle,
    window: WebviewWindow,
    subject: Option<Subject>,
    remember: bool,
    language: String,
) -> Result<bool, BrowserError> {
    static SLOT: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
    let owner = trusted_shell(&app, &window)?;
    let permit = SLOT
        .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(1)))
        .clone()
        .try_acquire_owned()
        .map_err(|_| policy("project-picker-busy"))?;
    run(app,move|app,state|{
  let _permit=permit;let rt=&state.core.browser;rt.sync_generation();let review=rt.project_review(&owner,subject.as_ref())?;
  if (review.private&&remember)||(subject.is_none()&&!remember){return Err(policy("project-duration"))}
  let zh=language=="zh";let title=if zh{"选择只读项目目录"}else{"Choose a read-only project folder"};
  let Some(path)=window.dialog().file().set_parent(&window).set_title(title).blocking_pick_folder() else{return Ok(false)};
  let scope=Authority::pick(&review.service.paths,&path.into_path().map_err(|_|policy("project-directory"))?,remember)?;
  let name=if review.private{if zh{"无痕浏览"}else{"Private browsing"}}else{&review.name};
  let duration=match (zh,remember){(true,true)=>"记住此项目",(true,false)=>"仅限此预览",(false,true)=>"Remember this project",(false,false)=>"This preview only"};
  let path=scope.row().path;
  let message=if zh{format!("身份：{name}\n目录：{path}\n范围：此目录及所有子目录中的只读文件。\n期限：{duration}\n不授予联网、写入或执行系统命令权限。")}else{format!("Identity: {name}\nFolder: {path}\nScope: Read-only files in this folder and all subfolders.\nDuration: {duration}\nThis does not grant network access, writes or system command execution.")};
  let yes=if zh{"允许读取"}else{"Allow read access"};let no=if zh{"取消"}else{"Cancel"};
  let result=window.dialog().message(message).title(title).parent(&window).buttons(MessageDialogButtons::OkCancelCustom(yes.into(),no.into())).blocking_show_with_result();
  if !matches!(&result,MessageDialogResult::Ok)&&!matches!(&result,MessageDialogResult::Custom(s) if s==yes){return Ok(false)}
  if trusted_shell(app,&window)?!=owner{return Err(stale("project-window"))}
  rt.sync_generation();rt.add_project(&owner,subject.as_ref(),&review,scope)?;Ok(true)
 }).await
}

/// A webpage cannot grant itself access: only a trusted host may request a
/// native, window-parented confirmation for this exact live local document.
#[tauri::command]
pub async fn browser_preview_network_origin(
    app: AppHandle,
    window: WebviewWindow,
    subject: Subject,
    origin: Option<String>,
    language: String,
) -> Result<bool, BrowserError> {
    static SLOT: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
    let owner = trusted_shell(&app, &window)?;
    let permit = SLOT
        .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(1)))
        .clone()
        .try_acquire_owned()
        .map_err(|_| policy("preview-network-busy"))?;
    run(app,move|app,state|{
        let _permit=permit;
        let rt=&state.core.browser;rt.sync_generation();
        let review=rt.project_review(&owner,Some(&subject))?;
        let origin=origin.as_deref().map(crate::browser::local::network_scope::development_origin)
            .transpose().map_err(|_|policy("preview-network-origin"))?;
        if let Some(ref site)=origin{
            let zh=language=="zh";
            let name=if review.private{if zh{"无痕浏览"}else{"Private browsing"}}else{&review.name};
            let (title,message,yes,no)=if zh{("允许此预览访问一个开发来源？",
                format!("身份：{name}\n来源：{site}\n仅允许当前本地文档使用此协议、主机和端口。不会授权其他站点，也不会更改代理、文件或系统权限。关闭文档或阻止联网即失效。"),"仅允许此来源","取消")}
                else{("Allow one development origin for this preview?",
                format!("Identity: {name}\nOrigin: {site}\nOnly this local document may use this scheme, host and port. No other origin, proxy, file or system permission is granted. Closing the document or blocking its network ends the grant."),"Allow this origin","Cancel")};
            let answer=window.dialog().message(message).title(title).parent(&window)
                .buttons(MessageDialogButtons::OkCancelCustom(yes.into(),no.into())).blocking_show_with_result();
            if !matches!(&answer,MessageDialogResult::Ok)&&!matches!(&answer,MessageDialogResult::Custom(v) if v==yes){return Ok(false);}
        }
        if trusted_shell(app,&window)?!=owner{return Err(stale("preview-network-window"));}
        rt.sync_generation();rt.preview_network_origin(&owner,&subject,&review,origin.as_deref())?;Ok(true)
    }).await
}
