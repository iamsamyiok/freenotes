use crate::{AppState, gitee::{GiteeClient, decode_content}};
use anyhow::{anyhow, Context};
use rusqlite::{params, OptionalExtension};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeSet, HashMap}, fs, path::{Component, Path, PathBuf}};
use tauri::{AppHandle, Emitter, Manager};
use walkdir::WalkDir;

#[derive(Clone, Copy)] pub enum SyncDirection { Pull, Push, Both }
#[derive(Debug, PartialEq, Eq)] pub enum Change { None, Upload, Download, Conflict }
pub fn compare(base:&str,local:&str,remote:&str)->Change {
    let l=local!=base; let r=remote!=base;
    match (l,r) { (false,false)=>Change::None, (true,false)=>Change::Upload, (false,true)=>Change::Download, (true,true) if local==remote=>Change::None, (true,true)=>Change::Conflict }
}
pub fn hash(bytes:&[u8])->String { hex::encode(Sha256::digest(bytes)) }
fn safe_join(root:&Path, rel:&str)->anyhow::Result<PathBuf> {
    let p=Path::new(rel);
    if rel.is_empty() || p.components().any(|c| !matches!(c,Component::Normal(_))) { return Err(anyhow!("非法相对路径：{rel}")); }
    let root_abs=fs::canonicalize(root).unwrap_or_else(|_|root.to_path_buf());
    let mut cur=root_abs.clone();
    for part in p.components() {
        cur.push(part);
        if cur.exists() {
            let canon=fs::canonicalize(&cur)?;
            if !canon.starts_with(&root_abs) { return Err(anyhow!("路径越界或符号链接越界：{rel}")); }
            cur=canon;
        }
    }
    Ok(cur)
}
fn client(app:&AppHandle)->anyhow::Result<GiteeClient> {
    let s=app.state::<AppState>(); let c=s.config.lock().map_err(|_|anyhow!("配置锁失败"))?.clone();
    let token=keyring::Entry::new("NoteFlow","gitee-token")?.get_password().map_err(|_|anyhow!("未配置 Gitee Token"))?;
    GiteeClient::new(c.gitee_owner,c.gitee_repo,c.gitee_branch,token)
}
fn db_state(app:&AppHandle, rel:&str)->anyhow::Result<Option<(Option<String>,Option<String>)>> {
    let s=app.state::<AppState>(); let db=s.db.lock().map_err(|_|anyhow!("数据库锁失败"))?;
    let mut q=db.conn.prepare("SELECT base_hash, remote_blob_sha FROM sync_state WHERE relative_path=?1")?;
    let mut rows=q.query([rel])?;
    if let Some(r)=rows.next()? { Ok(Some((r.get(0)?,r.get(1)?))) } else { Ok(None) }
}
fn save_state(app:&AppHandle,rel:&str,h:&str,sha:Option<&str>)->anyhow::Result<()> {
    let s=app.state::<AppState>(); let db=s.db.lock().map_err(|_|anyhow!("数据库锁失败"))?;
    db.conn.execute("INSERT INTO sync_state(relative_path,base_hash,remote_blob_sha,last_sync_time,local_exists,remote_exists) VALUES(?1,?2,?3,strftime('%s','now'),1,1) ON CONFLICT(relative_path) DO UPDATE SET base_hash=excluded.base_hash,remote_blob_sha=excluded.remote_blob_sha,last_sync_time=excluded.last_sync_time,local_exists=1,remote_exists=1",params![rel,h,sha])?;
    Ok(())
}
fn conflict_path(local:&Path)->PathBuf {
    let stem=local.file_stem().and_then(|s|s.to_str()).unwrap_or("note");
    let ext=local.extension().and_then(|s|s.to_str()).unwrap_or("txt");
    let mut i=1u32;
    loop { let suffix=if i==1 {"云端冲突副本".to_string()} else {format!("云端冲突副本 {i}")}; let p=local.with_file_name(format!("{stem} ({suffix}).{ext}")); if !p.exists(){return p;} i+=1; }
}
/// Replace without first deleting the original. A crash may leave a .bak file; startup recovery restores it if needed.
pub(crate) fn atomic_write(path:&Path, bytes:&[u8])->anyhow::Result<()> {
    if let Some(parent)=path.parent(){fs::create_dir_all(parent)?;}
    let tmp=path.with_file_name(format!(".noteflow-{}.tmp",uuid::Uuid::new_v4()));
    let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?; use std::io::Write; f.write_all(bytes)?; f.sync_all()?; drop(f);
    let original=path.file_name().and_then(|x|x.to_str()).unwrap_or("note");
    let backup=path.with_file_name(format!(".noteflow-backup-{original}-{}.bak",uuid::Uuid::new_v4()));
    let had_old=path.exists();
    if had_old { fs::rename(path,&backup).with_context(||format!("备份原文件失败：{}",path.display()))?; }
    if let Err(e)=fs::rename(&tmp,path) { if had_old { let _=fs::rename(&backup,path); } let _=fs::remove_file(&tmp); return Err(e.into()); }
    if had_old { let _=fs::remove_file(backup); }
    if let Some(parent)=path.parent(){ if let Ok(d)=fs::File::open(parent){let _=d.sync_all();} }
    Ok(())
}
/// Recover interrupted file replacements. If target is missing, restore newest backup; stale temps are discarded.
pub fn recover_local_files(root:&Path)->anyhow::Result<usize> {
    fs::create_dir_all(root)?; let mut recovered=0;
    let entries:Vec<PathBuf>=WalkDir::new(root).min_depth(1).follow_links(false).into_iter().filter_map(Result::ok).filter(|e|e.file_type().is_file()).map(|e|e.path().to_path_buf()).collect();
    for p in entries {
        let n=p.file_name().and_then(|x|x.to_str()).unwrap_or("");
        if n.starts_with(".noteflow-") && n.ends_with(".tmp") { let _=fs::remove_file(&p); continue; }
        if !n.starts_with(".noteflow-backup-") || !n.ends_with(".bak") { continue; }
        let middle=&n[".noteflow-backup-".len()..n.len()-".bak".len()];
        if middle.len()<37 { continue; }
        let original=&middle[..middle.len()-37];
        if original.is_empty(){continue;}
        let target=p.with_file_name(original);
        if !target.exists() { fs::rename(&p,&target)?; recovered+=1; }
        else {
            let recovery=root.join("_NoteFlow-Recovery"); fs::create_dir_all(&recovery)?;
            let dest=recovery.join(format!("{}-{}",uuid::Uuid::new_v4(),original)); fs::rename(&p,dest)?; recovered+=1;
        }
    }
    Ok(recovered)
}
async fn upload_and_get_sha(api:&GiteeClient, remote_path:&str, bytes:&[u8], message:&str, expected_sha:Option<&str>)->anyhow::Result<String> {
    let sha=api.upload(remote_path,bytes,message,expected_sha).await?;
    if !sha.is_empty(){return Ok(sha);}
    // Some API responses omit content.sha; verify by reading the committed file before advancing our base.
    let current=api.get_file(remote_path).await?;
    Ok(current.sha)
}
fn preserve_conflict(local:&Path,remote:&[u8])->anyhow::Result<bool> {
    let stem=local.file_stem().and_then(|s|s.to_str()).unwrap_or("note");
    let ext=local.extension().and_then(|s|s.to_str()).unwrap_or("txt");
    let p=local.with_file_name(format!("{stem} (云端冲突副本).{ext}"));
    if p.exists() { if fs::read(&p).map(|b|hash(&b)==hash(remote)).unwrap_or(false) { return Ok(false); } }
    let target=if p.exists(){conflict_path(local)}else{p}; atomic_write(&target,remote)?; Ok(true)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct TombstoneRecord { relative_path:String, deleted_at:i64, device_id:String }
fn marker_path(rel:&str)->String { format!(".noteflow-deletions/{}.json", hash(rel.as_bytes())) }
fn pending_tombstones(app:&AppHandle)->anyhow::Result<Vec<(String,i64,String,bool)>> {
    let s=app.state::<AppState>(); let db=s.db.lock().map_err(|_|anyhow!("数据库锁失败"))?;
    let mut q=db.conn.prepare("SELECT relative_path,deleted_at,device_id,cloud_authorized FROM tombstones WHERE synced=0 AND cloud_authorized=1 ORDER BY deleted_at")?;
    let rows=q.query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get::<_,i64>(3)?!=0)))?;
    Ok(rows.collect::<Result<Vec<_>,_>>()?)
}
fn save_tombstone(app:&AppHandle,t:&TombstoneRecord,authorized:bool,marker_sha:Option<&str>,synced:bool)->anyhow::Result<()> {
    let s=app.state::<AppState>(); let db=s.db.lock().map_err(|_|anyhow!("数据库锁失败"))?;
    db.conn.execute("INSERT INTO tombstones(relative_path,deleted_at,device_id,cloud_authorized,marker_sha,synced) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(relative_path) DO UPDATE SET deleted_at=excluded.deleted_at,device_id=excluded.device_id,cloud_authorized=excluded.cloud_authorized,marker_sha=COALESCE(excluded.marker_sha,tombstones.marker_sha),synced=excluded.synced",params![t.relative_path,t.deleted_at,t.device_id,authorized as i64,marker_sha,synced as i64])?; Ok(())
}
fn has_tombstone(app:&AppHandle,rel:&str)->anyhow::Result<bool> {
    let s=app.state::<AppState>(); let db=s.db.lock().map_err(|_|anyhow!("数据库锁失败"))?;
    let value:Option<i64>=db.conn.query_row("SELECT 1 FROM tombstones WHERE relative_path=?1",[rel],|r|r.get(0)).optional()?;
    Ok(value.is_some())
}
fn mark_tombstone_synced(app:&AppHandle,rel:&str,sha:&str)->anyhow::Result<()> {
    let s=app.state::<AppState>(); let db=s.db.lock().map_err(|_|anyhow!("数据库锁失败"))?;
    db.conn.execute("UPDATE tombstones SET synced=1,marker_sha=?2 WHERE relative_path=?1",params![rel,sha])?; Ok(())
}
fn remove_local_for_remote_delete(root:&Path,rel:&str,base:Option<&str>)->anyhow::Result<bool> {
    let path=safe_join(root,rel)?; if !path.exists(){return Ok(false);}
    let bytes=fs::read(&path)?; let current=hash(&bytes);
    if base.map(|b|b!=current).unwrap_or(true) { preserve_conflict(&path,&bytes)?; }
    if path.is_dir(){fs::remove_dir_all(&path)?;}else{fs::remove_file(&path)?;}
    Ok(true)
}

pub async fn run_sync(app:&AppHandle,direction:SyncDirection)->anyhow::Result<String> {
    let state=app.state::<AppState>(); let _guard=state.sync_lock.try_lock().map_err(|_|anyhow!("同步任务正在运行"))?;
    let cfg=state.config.lock().map_err(|_|anyhow!("配置锁失败"))?.clone();
    if cfg.gitee_repo.trim().is_empty(){return Err(anyhow!("尚未配置 Gitee 仓库"));}
    let api=client(app)?; api.test().await?;
    let root=PathBuf::from(&cfg.notes_root); fs::create_dir_all(&root)?;
    app.emit("sync-status","正在扫描本地与云端文件…").ok();
    let mut remote=collect_remote(&api,&cfg.gitee_path).await?; let mut local=collect_local(&root)?;
    let mut pulled=0; let mut pushed=0; let mut conflicts=0; let mut skipped=0; let mut deleted=0;

    // First apply deletion markers received from another device. A changed local copy is preserved as a conflict copy.
    let marker_keys:Vec<String>=remote.keys().filter(|k|k.starts_with(".noteflow-deletions/")&&k.ends_with(".json")).cloned().collect();
    for key in marker_keys {
        if let Some(marker)=remote.remove(&key) {
            if let Ok(t)=serde_json::from_slice::<TombstoneRecord>(&marker.bytes) {
                if !t.relative_path.is_empty() && !t.relative_path.starts_with(".") && !t.relative_path.split('/').any(|x|x=="..") {
                    let target=safe_join(&root,&t.relative_path)?;
                    // A file deliberately recreated after the deletion timestamp cancels the old tombstone.
                    let recreated=target.metadata().and_then(|m|m.modified()).ok().and_then(|v|v.duration_since(std::time::UNIX_EPOCH).ok()).map(|d|d.as_millis() as i64>t.deleted_at).unwrap_or(false);
                    if recreated {
                        api.delete(&remote_path(&cfg.gitee_path,&key),"NoteFlow: cancel deletion marker",&marker.sha).await?;
                        {let s=app.state::<AppState>();let db=s.db.lock().map_err(|e|e.to_string());if let Ok(db)=db {let _=db.conn.execute("DELETE FROM tombstones WHERE relative_path=?1",[&t.relative_path]);}}
                    } else {
                        let base=db_state(app,&t.relative_path)?.and_then(|x|x.0);
                        if remove_local_for_remote_delete(&root,&t.relative_path,base.as_deref())? { local.remove(&t.relative_path); deleted+=1; }
                        // If the content file still exists remotely (e.g. a crash after marker upload), finish deletion.
                        if let Some(rf)=remote.remove(&t.relative_path) {
                            api.delete(&remote_path(&cfg.gitee_path,&t.relative_path),"NoteFlow: complete deletion",&rf.sha).await?;
                        } else if let Ok(rf)=api.get_file(&remote_path(&cfg.gitee_path,&t.relative_path)).await {
                            api.delete(&remote_path(&cfg.gitee_path,&t.relative_path),"NoteFlow: complete deletion",&rf.sha).await?;
                        }
                        save_tombstone(app,&t,false,Some(&marker.sha),true)?;
                    }
                }
            }
        }
    }

    // Publish locally confirmed deletions. Marker is committed before deleting the Gitee content,
    // so a crash between the two operations is recoverable on the next run.
    if matches!(direction,SyncDirection::Push|SyncDirection::Both) {
        for (rel,deleted_at,device_id,_) in pending_tombstones(app)? {
            let t=TombstoneRecord{relative_path:rel.clone(),deleted_at,device_id};
            let marker=serde_json::to_vec_pretty(&t)?; let mp=marker_path(&rel);
            // Ensure the protocol directory exists on repositories whose contents API requires parent paths.
            let keep_path=remote_path(&cfg.gitee_path,".noteflow-deletions/.keep");
            if let Ok(existing_keep)=api.get_file(&keep_path).await {
                // Existing sentinel is already enough to establish the directory.
                let _=existing_keep;
            } else {
                let _=api.upload(&keep_path,b"NoteFlow deletion metadata directory\n","NoteFlow: initialize deletion metadata",None).await?;
            }
            let existing=api.get_file(&remote_path(&cfg.gitee_path,&mp)).await.ok();
            let marker_sha=upload_and_get_sha(&api,&remote_path(&cfg.gitee_path,&mp),&marker,&format!("NoteFlow: delete marker {rel}"),existing.as_ref().map(|x|x.sha.as_str())).await?;
            if let Some(rf)=remote.remove(&rel) {
                api.delete(&remote_path(&cfg.gitee_path,&rel),&format!("NoteFlow: delete {rel}"),&rf.sha).await?;
            } else if let Ok(rf)=api.get_file(&remote_path(&cfg.gitee_path,&rel)).await {
                api.delete(&remote_path(&cfg.gitee_path,&rel),&format!("NoteFlow: delete {rel}"),&rf.sha).await?;
            }
            mark_tombstone_synced(app,&rel,&marker_sha)?; deleted+=1;
        }
    }

    // Marker files are protocol metadata, never user notes.
    let all:BTreeSet<String>=local.keys().chain(remote.keys()).filter(|k|!k.starts_with(".noteflow-deletions/")).cloned().collect();
    for rel in all {
        if remote.contains_key(&marker_path(&rel)) { continue; }
        if has_tombstone(app,&rel)? { continue; }
        let lp=safe_join(&root,&rel)?; let l=local.get(&rel); let r=remote.get(&rel);
        let old=db_state(app,&rel)?; let base=old.as_ref().and_then(|x|x.0.clone());
        match (l,r) {
            (Some(lf),Some(rf)) if lf.hash==rf.hash => { save_state(app,&rel,&lf.hash,Some(&rf.sha))?; }
            (None,Some(rf)) => {
                if matches!(direction,SyncDirection::Pull|SyncDirection::Both) {
                    // Re-check after the remote scan: a user may have created this file meanwhile.
                    if lp.exists() {
                        let now=fs::read(&lp)?;
                        if hash(&now)==rf.hash { save_state(app,&rel,&rf.hash,Some(&rf.sha))?; }
                        else if preserve_conflict(&lp,&rf.bytes)? { conflicts+=1; }
                    } else { atomic_write(&lp,&rf.bytes)?; save_state(app,&rel,&rf.hash,Some(&rf.sha))?; pulled+=1; }
                } else { skipped+=1; }
            }
            (Some(lf),None) => {
                // Remote disappearance is not propagated as a local deletion. Restore/publish the local copy.
                if matches!(direction,SyncDirection::Push|SyncDirection::Both) {
                    let rp=remote_path(&cfg.gitee_path,&rel); let sha=upload_and_get_sha(&api,&rp,&lf.bytes,&format!("NoteFlow: restore {rel}"),None).await?;
                    save_state(app,&rel,&lf.hash,Some(&sha))?; pushed+=1;
                } else { skipped+=1; }
            }
            (Some(lf),Some(rf)) => match base.as_deref() {
                Some(b) => match compare(b,&lf.hash,&rf.hash) {
                    Change::None => { save_state(app,&rel,&lf.hash,Some(&rf.sha))?; }
                    Change::Upload if matches!(direction,SyncDirection::Push|SyncDirection::Both) => {
                        let sha=upload_and_get_sha(&api,&remote_path(&cfg.gitee_path,&rel),&lf.bytes,&format!("NoteFlow: update {rel}"),Some(&rf.sha)).await?;
                        save_state(app,&rel,&lf.hash,Some(&sha))?; pushed+=1;
                    }
                    Change::Download if matches!(direction,SyncDirection::Pull|SyncDirection::Both) => {
                        // Do not overwrite edits made after the local snapshot was taken.
                        let now=fs::read(&lp)?;
                        if hash(&now)!=lf.hash { if preserve_conflict(&lp,&rf.bytes)? { conflicts+=1; } }
                        else { atomic_write(&lp,&rf.bytes)?; save_state(app,&rel,&rf.hash,Some(&rf.sha))?; pulled+=1; }
                    }
                    Change::Conflict => { if preserve_conflict(&lp,&rf.bytes)? { conflicts+=1; } }
                    _ => { skipped+=1; }
                },
                None => { // First contact: no trusted common ancestor; preserve both versions.
                    if preserve_conflict(&lp,&rf.bytes)? { conflicts+=1; }
                }
            },
            (None,None)=>{}
        }
    }
    let msg=format!("同步完成：下载 {pulled}，上传 {pushed}，删除 {deleted}，冲突副本 {conflicts}，跳过 {skipped}");
    app.emit("sync-status",msg.clone()).ok(); Ok(msg)
}
#[derive(Clone)] struct LocalFile{bytes:Vec<u8>,hash:String}
#[derive(Clone)] struct RemoteFile{bytes:Vec<u8>,hash:String,sha:String}
fn collect_local(root:&Path)->anyhow::Result<HashMap<String,LocalFile>> {
    let mut m=HashMap::new();
    for e in WalkDir::new(root).follow_links(false).into_iter().filter_map(Result::ok) {
        if !e.file_type().is_file(){continue;} let p=e.path();
        let rel=p.strip_prefix(root)?.to_string_lossy().replace('\\',"/");
        if rel.starts_with(".noteflow-")||rel.starts_with("_NoteFlow-Recovery/")||rel=="_NoteFlow-Recovery"{continue;}
        let bytes=fs::read(p)?; if std::str::from_utf8(&bytes).is_err(){continue;}
        m.insert(rel,LocalFile{hash:hash(&bytes),bytes});
    } Ok(m)
}
async fn collect_remote(api:&GiteeClient,base:&str)->anyhow::Result<HashMap<String,RemoteFile>> {
    let mut out=HashMap::new(); let mut stack=vec![(base.trim_matches('/').to_string(),String::new())];
    while let Some((dir,rel_dir))=stack.pop() {
        let entries=api.list_dir(&dir).await?;
        for e in entries {
            if e.name.is_empty()||e.name=="."||e.name==".."||e.name.contains('/')||e.name.contains('\\'){return Err(anyhow!("Gitee 返回了非法文件名"));}
            let rel=if rel_dir.is_empty(){e.name.clone()}else{format!("{rel_dir}/{}",e.name)};
            let rp=if dir.is_empty(){e.name.clone()}else{format!("{dir}/{}",e.name)};
            if e.r#type.as_deref()==Some("dir"){stack.push((rp,rel));}
            else if e.r#type.as_deref()==Some("file") {
                let content=api.get_file(&rp).await?; let bytes=decode_content(&content)?;
                if std::str::from_utf8(&bytes).is_ok(){out.insert(rel,RemoteFile{hash:hash(&bytes),bytes,sha:content.sha});}
            }
        }
    } Ok(out)
}
fn remote_path(base:&str,rel:&str)->String{if base.trim_matches('/').is_empty(){rel.to_string()}else{format!("{}/{}",base.trim_matches('/'),rel)}}

#[cfg(test)] mod tests {
 use super::*;
 #[test] fn three_way_matrix(){assert_eq!(compare("A","A","A"),Change::None);assert_eq!(compare("A","B","A"),Change::Upload);assert_eq!(compare("A","A","C"),Change::Download);assert_eq!(compare("A","B","B"),Change::None);assert_eq!(compare("A","B","C"),Change::Conflict);}
 #[test] fn deletion_marker_path_is_stable_and_namespaced(){let a=marker_path("folder/note.txt");let b=marker_path("folder/note.txt");assert_eq!(a,b);assert!(a.starts_with(".noteflow-deletions/"));assert!(a.ends_with(".json"));}
 #[test] fn path_traversal_rejected(){let d=std::env::temp_dir().join(format!("nf-test-{}",uuid::Uuid::new_v4()));fs::create_dir_all(&d).unwrap();assert!(safe_join(&d,"../escape.txt").is_err());let _=fs::remove_dir_all(d);}
 #[test] fn atomic_write_replaces_content(){let d=std::env::temp_dir().join(format!("nf-test-{}",uuid::Uuid::new_v4()));fs::create_dir_all(&d).unwrap();let p=d.join("a.txt");fs::write(&p,b"old").unwrap();atomic_write(&p,b"new").unwrap();assert_eq!(fs::read(&p).unwrap(),b"new");let _=fs::remove_dir_all(d);}
}
