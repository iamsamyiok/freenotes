use anyhow::{anyhow,Context};
use base64::{engine::general_purpose::STANDARD,Engine};
use reqwest::{Client,StatusCode};
use serde::{Deserialize,Serialize};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Clone)]
pub struct GiteeClient { client:Client, owner:String, repo:String, branch:String, token:String }
#[derive(Debug,Deserialize)]
pub struct ContentResponse {
    pub name:String, pub path:String, pub sha:String,
    pub content:Option<String>, pub encoding:Option<String>,
    pub download_url:Option<String>, pub r#type:Option<String>,
    #[serde(default)] pub size:Option<u64>
}
#[derive(Debug,Serialize)]
struct CreateOrUpdate<'a>{
    access_token:&'a str, content:String, message:&'a str, branch:&'a str,
    #[serde(skip_serializing_if="Option::is_none")]
    sha:Option<&'a str>
}

impl GiteeClient {
    pub fn new(owner:String,repo:String,branch:String,token:String)->anyhow::Result<Self>{
        if owner.trim().is_empty()||repo.trim().is_empty()||token.trim().is_empty(){return Err(anyhow!("请完整配置 Gitee 用户名、仓库和 Token"));}
        let client=Client::builder().timeout(Duration::from_secs(20)).user_agent("NoteFlow/0.2").build()?;
        Ok(Self{client,owner,repo,branch,token})
    }
    fn base(&self)->String{format!("https://gitee.com/api/v5/repos/{}/{}/contents",self.owner,self.repo)}
    pub async fn test(&self)->anyhow::Result<String>{
        let url=format!("https://gitee.com/api/v5/repos/{}/{}",self.owner,self.repo);
        let r=self.client.get(url).query(&[("access_token",&self.token)]).send().await?;
        if !r.status().is_success(){return Err(anyhow!("Gitee 仓库验证失败：HTTP {}",r.status()));}
        Ok("Gitee 仓库连接成功".into())
    }
    pub async fn get_file(&self,path:&str)->anyhow::Result<ContentResponse>{
        let url=format!("{}/{}",self.base(),encode_path(path));
        let r=self.client.get(url).query(&[("access_token",&self.token),("ref",&self.branch)]).send().await?;
        if r.status()==StatusCode::NOT_FOUND{return Err(anyhow!("REMOTE_NOT_FOUND"));}
        if !r.status().is_success(){return Err(anyhow!("读取远程文件失败：HTTP {}",r.status()));}
        Ok(r.json().await?)
    }
    pub async fn list_dir(&self,path:&str)->anyhow::Result<Vec<ContentResponse>>{
        let url=if path.is_empty(){self.base()}else{format!("{}/{}",self.base(),encode_path(path))};
        let r=self.client.get(url).query(&[("access_token",&self.token),("ref",&self.branch)]).send().await?;
        if r.status()==StatusCode::NOT_FOUND { return Ok(Vec::new()); }
        if !r.status().is_success(){return Err(anyhow!("读取远程目录失败：HTTP {}",r.status()));}
        Ok(r.json().await?)
    }
    pub async fn upload(&self,path:&str,bytes:&[u8],message:&str,sha:Option<&str>)->anyhow::Result<String>{
        let url=format!("{}/{}",self.base(),encode_path(path));
        // 归一化: 空字符串 sha 同样会导致 Gitee "sha is empty"
        let sha=sha.filter(|s|!s.trim().is_empty());
        let body=CreateOrUpdate{access_token:&self.token,content:STANDARD.encode(bytes),message,branch:&self.branch,sha};
        let r=self.client.put(&url).json(&body).send().await?;
        if r.status().is_success(){
            let v:serde_json::Value=r.json().await?;
            let new_sha=v.pointer("/content/sha").and_then(|x|x.as_str()).or_else(||v.pointer("/commit/tree/sha").and_then(|x|x.as_str())).unwrap_or("").to_string();
            return Ok(new_sha);
        }
        let status=r.status();
        let err_body=r.text().await.unwrap_or_default();
        // PUT(更新语义)失败 → 自动降级 POST(新建语义): 文件可能已被并发删除
        let retry=self.client.post(&url).json(&json!({"access_token":&self.token,"content":STANDARD.encode(bytes),"message":format!("{message} (fallback create)"),"branch":&self.branch})).send().await?;
        if !retry.status().is_success(){
            let rstatus=retry.status();
            let rbody=retry.text().await.unwrap_or_default();
            return Err(anyhow!("上传失败 HTTP {status}/{rstatus}: {err_body} | {rbody}"));
        }
        let v:serde_json::Value=retry.json().await?;
        Ok(v.pointer("/content/sha").and_then(|x|x.as_str()).unwrap_or("").to_string())
    }
    pub async fn delete(&self,path:&str,message:&str,sha:&str)->anyhow::Result<()>{
        let url=format!("{}/{}",self.base(),encode_path(path));
        let body=serde_json::json!({"access_token":self.token,"message":message,"branch":self.branch,"sha":sha});
        let r=self.client.delete(url).json(&body).send().await?;
        if !r.status().is_success(){return Err(anyhow!("删除远程文件失败：HTTP {}",r.status()));} Ok(())
    }
}
fn encode_path(p:&str)->String{p.split('/').map(urlencoding::encode).collect::<Vec<_>>().join("/")}

pub fn decode_content(r:&ContentResponse)->anyhow::Result<Vec<u8>>{
    let c=r.content.as_ref().ok_or_else(||anyhow!("Gitee 响应未包含文件内容"))?;
    let cleaned=c.replace('\n',"");
    match r.encoding.as_deref(){Some("base64")=>Ok(STANDARD.decode(cleaned.trim())?),_=>Ok(c.as_bytes().to_vec())}
}
