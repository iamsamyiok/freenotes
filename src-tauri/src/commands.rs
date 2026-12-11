use crate::{AppState,config::{self,AppConfig},db::Database,gitee::{GiteeClient,self},sync};
use serde_json::json;
use serde::{Deserialize,Serialize};
use std::{fs,path::{Path,PathBuf}};
use tauri::{AppHandle,Manager};
use tauri_plugin_dialog::DialogExt;
use walkdir::WalkDir;

#[derive(Serialize)]pub struct TreeItem{ name:String,kind:String,children:Vec<TreeItem> }
#[derive(Serialize)]pub struct NoteData{content:String}
#[derive(Serialize)]pub struct SearchResult{path:String,name:String,snippet:String}
#[derive(Serialize)]pub struct SettingsView{
    notes_root:String,default_extension:String,auto_save_delay_ms:u64,startup_sync:bool,exit_sync:bool,theme:String,sidebar_width:u16,editor_font_size:u8,
    gitee_owner:String,gitee_repo:String,gitee_branch:String,gitee_path:String,last_opened:Option<String>
}
impl From<AppConfig> for SettingsView{fn from(c:AppConfig)->Self{Self{notes_root:c.notes_root,default_extension:c.default_extension,auto_save_delay_ms:c.auto_save_delay_ms,startup_sync:c.startup_sync,exit_sync:c.exit_sync,theme:c.theme,sidebar_width:c.sidebar_width,editor_font_size:c.editor_font_size,gitee_owner:c.gitee_owner,gitee_repo:c.gitee_repo,gitee_branch:c.gitee_branch,gitee_path:c.gitee_path,last_opened:c.last_opened}}}
fn root(app:&AppHandle)->Result<PathBuf,String>{let s=app.state::<AppState>();let c=s.config.lock().map_err(|e|e.to_string())?;let p=PathBuf::from(&c.notes_root);fs::create_dir_all(&p).map_err(|e|e.to_string())?;Ok(p)}
fn safe(root:&Path,rel:&str)->Result<PathBuf,String>{let p=Path::new(rel);if p.is_absolute()||p.components().any(|c|matches!(c,std::path::Component::ParentDir|std::path::Component::RootDir|std::path::Component::Prefix(_))){return Err("非法文件路径".into());}Ok(root.join(p))}
fn scan_dir(dir:&Path)->Result<Vec<TreeItem>,String>{
    let mut out=Vec::new();let rd=fs::read_dir(dir).map_err(|e|e.to_string())?;
    for e in rd{let e=e.map_err(|e|e.to_string())?;let p=e.path();let name=e.file_name().to_string_lossy().to_string();if name.starts_with('.'){continue;}
        if p.is_dir(){out.push(TreeItem{name,kind:"directory".into(),children:scan_dir(&p)?});}
        else if p.is_file()&&is_text_name(&name){out.push(TreeItem{name,kind:"file".into(),children:vec![]});}
    }Ok(out)
}
fn is_text_name(n:&str)->bool{let x=n.rsplit('.').next().unwrap_or("").to_lowercase();matches!(x.as_str(),"txt"|"md"|"markdown"|"log"|"json"|"yaml"|"yml"|"csv")}
#[tauri::command]pub fn initialize(app:AppHandle)->Result<(),String>{let p=root(&app)?;sync::recover_local_files(&p).map_err(|e|e.to_string())?;Ok(())}
#[tauri::command]pub fn list_tree(app:AppHandle)->Result<Vec<TreeItem>,String>{scan_dir(&root(&app)?)}
#[tauri::command]pub fn read_note(app:AppHandle,relative_path:String)->Result<NoteData,String>{let p=safe(&root(&app)?,&relative_path)?;let b=fs::read(p).map_err(|e|e.to_string())?;let content=String::from_utf8(b).map_err(|_|"文件不是有效 UTF-8 文本".to_string())?;Ok(NoteData{content})}
#[tauri::command]pub fn write_note(app:AppHandle,relative_path:String,content:String)->Result<(),String>{
    let p=safe(&root(&app)?,&relative_path)?;if let Some(parent)=p.parent(){fs::create_dir_all(parent).map_err(|e|e.to_string())?;}
    sync::atomic_write(&p,content.as_bytes()).map_err(|e|e.to_string())?;
    {let s=app.state::<AppState>();let db=s.db.lock().map_err(|e|e.to_string())?;let _=db.conn.execute("DELETE FROM tombstones WHERE relative_path=?1",[&relative_path]);let _=db.add_job(&relative_path,"upload");}Ok(())
}
#[tauri::command]pub fn create_note(app:AppHandle,name:String)->Result<String,String>{
    let n=name.trim();if n.is_empty()||n.contains('/')||n.contains('\\'){return Err("文件名无效".into());}
    let n=if Path::new(n).extension().is_some(){n.to_string()}else{format!("{n}.txt")};
    let p=safe(&root(&app)?,&n)?;if p.exists(){return Err("同名文件已存在".into());}
    sync::atomic_write(&p,b"").map_err(|e|e.to_string())?;
    {let s=app.state::<AppState>();let db=s.db.lock().map_err(|e|e.to_string())?;let _=db.conn.execute("DELETE FROM tombstones WHERE relative_path=?1",[&n]);}Ok(n)
}
#[tauri::command]pub fn create_folder(app:AppHandle,parent_path:String,name:String)->Result<(),String>{
    if name.trim().is_empty()||name.contains('/')||name.contains('\\'){return Err("文件夹名称无效".into());}
    let p=safe(&root(&app)?,&parent_path)?.join(name);fs::create_dir_all(p).map_err(|e|e.to_string())
}
#[tauri::command]pub fn rename_path(app:AppHandle,relative_path:String,new_name:String)->Result<String,String>{
    if new_name.trim().is_empty()||new_name.contains('/')||new_name.contains('\\'){return Err("名称无效".into());}
    let r=root(&app)?;let old=safe(&r,&relative_path)?;let new=old.with_file_name(&new_name);
    fs::rename(old,&new).map_err(|e|e.to_string())?;
    let parent=Path::new(&relative_path).parent().map(|p|p.to_string_lossy().to_string()).unwrap_or_default();
    Ok(if parent.is_empty(){new_name}else{format!("{parent}/{new_name}")})
}
#[tauri::command]pub fn delete_path(app:AppHandle,relative_path:String,confirm_cloud_delete:bool)->Result<(),String>{
    let r=root(&app)?; let p=safe(&r,&relative_path)?;
    if !p.exists(){return Err("文件已不存在".into());}
    // Persist the tombstone before removing local data: a crash can never silently lose the deletion intent.
    let s=app.state::<AppState>();
    let mut targets=Vec::new();
    if p.is_dir(){
        for entry in WalkDir::new(&p).follow_links(false).into_iter().filter_map(Result::ok){
            if entry.file_type().is_file() && is_text_name(&entry.file_name().to_string_lossy()) {
                let rel=entry.path().strip_prefix(&r).map_err(|e|e.to_string())?.to_string_lossy().replace('\\',"/");
                targets.push(rel);
            }
        }
    } else { targets.push(relative_path.clone()); }
    {
        let db=s.db.lock().map_err(|e|e.to_string())?;
        let tx=db.conn.unchecked_transaction().map_err(|e|e.to_string())?;
        for target in targets {
            tx.execute(
                "INSERT INTO tombstones(relative_path,deleted_at,device_id,cloud_authorized,marker_sha,synced) VALUES(?1,(strftime('%s','now')*1000),?2,?3,NULL,0) ON CONFLICT(relative_path) DO UPDATE SET deleted_at=excluded.deleted_at,device_id=excluded.device_id,cloud_authorized=excluded.cloud_authorized,marker_sha=NULL,synced=0",
                rusqlite::params![target,"noteflow-device",if confirm_cloud_delete {1} else {0}]
            ).map_err(|e|e.to_string())?;
        }
        tx.commit().map_err(|e|e.to_string())?;
    }
    if p.is_dir(){fs::remove_dir_all(p).map_err(|e|e.to_string())?;}else{fs::remove_file(p).map_err(|e|e.to_string())?;}
    Ok(())
}
#[tauri::command]pub fn search_notes(app:AppHandle,query:String)->Result<Vec<SearchResult>,String>{
    let r=root(&app)?;let q=query.to_lowercase();let mut out=Vec::new();
    for e in WalkDir::new(&r).follow_links(false).into_iter().filter_map(Result::ok){if !e.file_type().is_file(){continue;}let name=e.file_name().to_string_lossy().to_string();if !is_text_name(&name){continue;}
        let rel=e.path().strip_prefix(&r).unwrap().to_string_lossy().replace('\\',"/");let bytes=match fs::read(e.path()){Ok(b)=>b,Err(_)=>continue};let text=match String::from_utf8(bytes){Ok(t)=>t,Err(_)=>continue};
        if name.to_lowercase().contains(&q)||text.to_lowercase().contains(&q){let lower=text.to_lowercase();let i=lower.find(&q).unwrap_or(0);let start=i.saturating_sub(25);let end=(i+q.len()+65).min(text.len());let snippet=text.get(start..end).unwrap_or("").replace('\n'," ");out.push(SearchResult{path:rel,name,snippet});}
        if out.len()>=100{break;}
    }Ok(out)
}
#[tauri::command]pub fn get_settings(app:AppHandle)->Result<SettingsView,String>{let s=app.state::<AppState>();let c=s.config.lock().map_err(|e|e.to_string())?.clone();Ok(c.into())}
#[derive(Deserialize)]pub struct SettingsInput{notes_root:String,default_extension:String,auto_save_delay_ms:u64,startup_sync:bool,exit_sync:bool,theme:String,sidebar_width:u16,editor_font_size:u8,gitee_owner:String,gitee_repo:String,gitee_branch:String,gitee_path:String,last_opened:Option<String>}
#[tauri::command]pub fn save_settings(app:AppHandle,settings:SettingsInput,token:Option<String>)->Result<(),String>{
    let c=AppConfig{notes_root:settings.notes_root,default_extension:settings.default_extension,auto_save_delay_ms:settings.auto_save_delay_ms,startup_sync:settings.startup_sync,exit_sync:settings.exit_sync,theme:settings.theme,sidebar_width:settings.sidebar_width,editor_font_size:settings.editor_font_size,gitee_owner:settings.gitee_owner,gitee_repo:settings.gitee_repo,gitee_branch:settings.gitee_branch,gitee_path:settings.gitee_path,last_opened:settings.last_opened};
    fs::create_dir_all(&c.notes_root).map_err(|e|e.to_string())?;
    let s=app.state::<AppState>();
    let previous=s.config.lock().map_err(|e|e.to_string())?.clone();
    let sync_identity_changed=previous.notes_root!=c.notes_root || previous.gitee_owner!=c.gitee_owner || previous.gitee_repo!=c.gitee_repo || previous.gitee_branch!=c.gitee_branch || previous.gitee_path!=c.gitee_path;
    if let Some(t)=token{if !t.trim().is_empty(){keyring::Entry::new("NoteFlow","gitee-token").map_err(|e|e.to_string())?.set_password(&t).map_err(|e|e.to_string())?;}}
    config::save(&app,&c).map_err(|e|e.to_string())?;
    if sync_identity_changed { let db=s.db.lock().map_err(|e|e.to_string())?; db.conn.execute("DELETE FROM sync_state",[]).map_err(|e|e.to_string())?; db.conn.execute("DELETE FROM sync_jobs",[]).map_err(|e|e.to_string())?; }
    *s.config.lock().map_err(|e|e.to_string())?=c;Ok(())
}
#[tauri::command]pub async fn choose_notes_folder(app:AppHandle)->Option<String>{app.dialog().file().blocking_pick_folder().and_then(|p|p.into_path().ok()).map(|p|p.to_string_lossy().to_string())}
#[tauri::command]pub async fn test_gitee_connection(app:AppHandle,token:Option<String>)->Result<String,String>{
    let s=app.state::<AppState>();let c=s.config.lock().map_err(|e|e.to_string())?.clone();
    let t=if let Some(t)=token{t}else{keyring::Entry::new("NoteFlow","gitee-token").map_err(|e|e.to_string())?.get_password().map_err(|e|e.to_string())?};
    GiteeClient::new(c.gitee_owner,c.gitee_repo,c.gitee_branch,t).map_err(|e|e.to_string())?.test().await.map_err(|e|e.to_string())
}
#[tauri::command]pub async fn sync_now(app:AppHandle)->Result<String,String>{sync::run_sync(&app,sync::SyncDirection::Both).await.map_err(|e|e.to_string())}

#[tauri::command]pub fn confirm_close(app:AppHandle){let s=app.state::<crate::AppState>();s.close_notify.notify_one();}

// ---------------- 云端文件操作(v2.3: 文件树三态合并 + 单文件上传/下载) ----------------

#[derive(Serialize)]
pub struct CloudItem { name:String, sha:String, size:u64, state:String } // local | remote | dual

#[tauri::command]pub async fn list_cloud(app:AppHandle)->Result<Vec<CloudItem>,String>{
    let s=app.state::<AppState>();let c=s.config.lock().map_err(|e|e.to_string())?.clone();
    let api=sync::client(&app).map_err(|e|e.to_string())?;
    let remote=api.list_dir(&c.gitee_path).await.map_err(|e|e.to_string())?;
    let root=root(&app)?;
    let mut out=Vec::new();
    for e in remote.iter().filter(|x|x.r#type.as_deref()==Some("file")) {
        let name=e.name.clone(); let sha=e.sha.clone(); let size=e.size.unwrap_or(0);
        let local_exists=root.join(&name).exists();
        let state=if local_exists{"dual"}else{"remote"}.to_string();
        out.push(CloudItem{name,sha,size,state});
    }
    // 本地独有文件也列出(state=local)
    for e in WalkDir::new(&root).max_depth(1).into_iter().filter_map(Result::ok) {
        let name=e.file_name().to_string_lossy().to_string();
        if name.starts_with('.')||!e.file_type().is_file(){continue;}
        if !out.iter().any(|x|x.name==name){out.push(CloudItem{name,sha:String::new(),size:e.metadata().map(|m|m.len()).unwrap_or(0),state:"local".into()});}
    }
    Ok(out)
}

#[tauri::command]pub async fn download_from_cloud(app:AppHandle,name:String)->Result<NoteData,String>{
    let s=app.state::<AppState>();let c=s.config.lock().map_err(|e|e.to_string())?.clone();
    let api=sync::client(&app).map_err(|e|e.to_string())?;
    let resp=api.get_file(&format!("{}/{}",c.gitee_path.trim_matches('/'),name)).await.map_err(|e|e.to_string())?;
    let bytes=gitee::decode_content(&resp).map_err(|e|e.to_string())?;
    let p=safe(&root(&app)?,&name)?;
    sync::atomic_write(&p,&bytes).map_err(|e|e.to_string())?;
    // 记录同步基准: 远端拉取完成 → base=当前内容哈希, remote=云端 sha
    let content=String::from_utf8(bytes).unwrap_or_default();
    {
        let s2=app.state::<AppState>();let db=s2.db.lock().map_err(|e|e.to_string())?;
        db.conn.execute("INSERT INTO sync_state(relative_path,base_hash,remote_blob_sha,last_sync_time,local_exists,remote_exists) VALUES(?1,?2,?3,strftime('%s','now'),1,1) ON CONFLICT(relative_path) DO UPDATE SET base_hash=excluded.base_hash,remote_blob_sha=excluded.remote_blob_sha,last_sync_time=excluded.last_sync_time,local_exists=1,remote_exists=1",
            rusqlite::params![name,sync::hash(content.as_bytes()),&resp.sha]).map_err(|e|e.to_string())?;
    }
    Ok(NoteData{content})
}

#[tauri::command]pub async fn upload_to_cloud(app:AppHandle,name:String)->Result<String,String>{
    let p=safe(&root(&app)?,&name)?;
    let bytes=fs::read(&p).map_err(|e|e.to_string())?;
    let s=app.state::<AppState>();let c=s.config.lock().map_err(|e|e.to_string())?.clone();
    let api=sync::client(&app).map_err(|e|e.to_string())?;
    // 查云端 sha(存在则 PUT, 不存在则 POST)
    let remote=api.list_dir(&c.gitee_path).await.map_err(|e|e.to_string())?;
    let sha=remote.iter().find(|x|x.name==name).map(|x|x.sha.clone());
    let msg=if sha.is_some(){"NoteFlow: manual upload (update)"}else{"NoteFlow: manual upload (create)"};
    let new_sha=api.upload(&format!("{}/{}",c.gitee_path.trim_matches('/'),name),&bytes,msg,sha.as_deref()).await.map_err(|e|e.to_string())?;
    {
        let s2=app.state::<AppState>();let db=s2.db.lock().map_err(|e|e.to_string())?;
        db.conn.execute("INSERT INTO sync_state(relative_path,base_hash,remote_blob_sha,last_sync_time,local_exists,remote_exists) VALUES(?1,?2,?3,strftime('%s','now'),1,1) ON CONFLICT(relative_path) DO UPDATE SET base_hash=excluded.base_hash,remote_blob_sha=excluded.remote_blob_sha,last_sync_time=excluded.last_sync_time,local_exists=1,remote_exists=1",
            rusqlite::params![name,sync::hash(&bytes),&new_sha]).map_err(|e|e.to_string())?;
    }
    Ok(new_sha)
}

#[tauri::command]pub fn rename_note(app:AppHandle,relative_path:String,new_name:String)->Result<String,String>{
    let n=new_name.trim();
    if n.is_empty()||n.contains('/')||n.chars().any(|c|c as u32==92){return Err("文件名无效".into());}
    let n=if Path::new(n).extension().is_some(){n.to_string()}else{format!("{n}.md")};
    let r=root(&app)?;let old=safe(&r,&relative_path)?;let new=old.with_file_name(&n);
    if new.exists(){return Err("目标文件名已存在".into());}
    fs::rename(old,&new).map_err(|e|e.to_string())?;
    let parent=Path::new(&relative_path).parent().map(|p|p.to_string_lossy().to_string()).unwrap_or_default();
    Ok(if parent.is_empty(){n}else{format!("{parent}/{n}")})
}
