import "./style.css";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

const $ = (s) => document.querySelector(s);
const editor = document.createElement("textarea");
const state = {
  tree: [], current: null, dirty: false, saveTimer: null,
  settings: null, syncBusy: false, closing: false, searchTimer: null,
  cloudItems: []
};

document.querySelector("#app").innerHTML = `
<div class="shell">
  <aside class="sidebar" id="sidebar">
    <div class="brand"><div class="logo">N</div><b>NoteFlow</b><span class="ver">0.2</span></div>
    <div class="side-search"><span>⌕</span><input id="search" placeholder="搜索笔记…"><kbd>Ctrl K</kbd></div>
    <div class="section-title"><span>我的笔记</span><button class="mini" id="newNote" title="新建笔记">＋</button></div>
    <div id="tree" class="tree"></div>
    <div class="cloud-legend"><span>🔗 双端</span><span>☁️ 仅云端</span><span>💻 仅本地</span></div>
    <div class="side-footer">
      <div class="cloud-card"><span class="status-dot"></span><div><b id="cloudLabel">本地模式</b><small id="cloudSub">尚未配置 Gitee</small></div></div>
      <button class="sync-button" id="syncNow">↻　立即同步</button>
      <button class="settings-button" id="settingsOpen">⚙　设置与云同步</button>
    </div>
  </aside>
  <main class="main">
    <header class="topbar">
      <button class="icon-button" id="toggleSidebar" title="折叠目录">☰</button>
      <div class="breadcrumb" id="breadcrumb">我的笔记</div>
      <div class="top-actions">
        <span class="save-state" id="saveState"><i></i>本地已保存</span>
        <button class="top-button" id="findBtn">查找</button>
        <button class="top-button primary" id="saveBtn">保存</button>
      </div>
    </header>
    <section class="editor-wrap">
      <div class="doc-head">
        <input id="noteTitle" class="note-title" placeholder="选择或新建一篇笔记" disabled>
        <div class="doc-meta" id="docMeta">纯文本 · UTF-8</div>
      </div>
      <textarea id="editor" spellcheck="false" placeholder="从这里开始记录……" disabled></textarea>
      <div id="empty" class="empty-state"><div class="empty-icon">✎</div><b>记录此刻的想法</b><span>从左侧选择一篇笔记，或新建笔记。</span><button id="emptyNew">新建笔记</button></div>
    </section>
    <footer class="statusbar"><span id="fileType">TXT</span><span>UTF-8</span><span id="counts">0 字 · 0 行</span><span class="push"></span><span id="syncStatus">本地优先</span><span>NoteFlow 0.2</span></footer>
  </main>
</div>
<div class="modal-backdrop hidden" id="modal">
  <section class="modal">
    <header><b>设置</b><button class="mini" id="modalClose">×</button></header>
    <div class="settings-body">
      <h3>本地笔记</h3>
      <label>笔记根目录</label>
      <div class="path-row"><input id="rootPath"><button class="mini" id="chooseRoot">选择</button></div>
      <h3>Gitee 云同步</h3>
      <label>用户名</label><input id="giteeOwner" placeholder="例如 muxinyide">
      <label>仓库</label><input id="giteeRepo" placeholder="例如 personal-notes">
      <label>分支</label><input id="giteeBranch" placeholder="master">
      <label>仓库内目录</label><input id="giteePath" placeholder="notes">
      <label>Gitee Token（留空则沿用已保存的）</label>
      <input id="giteeToken" type="password" placeholder="••••••••">
      <div class="settings-message" id="settingsMessage"></div>
      <div class="settings-actions">
        <button id="testGitee">测试连接</button>
        <button class="primary" id="saveSettings">保存设置</button>
      </div>
    </div>
  </section>
</div>
<div id="ctx-menu" class="ctx-menu hidden"></div>
<div id="confirm-dialog" class="modal-backdrop hidden">
  <section class="modal confirm-modal">
    <header><b id="confirm-title">确认</b></header>
    <div class="confirm-body">
      <p id="confirm-text">确定要删除这篇笔记吗？</p>
      <div class="confirm-actions">
        <button id="confirm-cancel">取消</button>
        <button id="confirm-ok" class="danger">确定删除</button>
      </div>
    </div>
  </section>
</div>
`;

// ---------- 右键菜单(自定义 HTML, 删除需二次确认) ----------
let ctxTarget = null;
let ctxKind = null;

function openCtxMenu(ev, path, kind) {
  ctxTarget = path; ctxKind = kind;
  const menu = $("ctx-menu");
  const isCloudOnly = path.startsWith("cloud:");
  const items = [];
  if (!isCloudOnly) items.push(`<div class="ctx-item" data-act="open">📂 打开</div>`);
  if (!isCloudOnly) items.push(`<div class="ctx-item" data-act="rename">✏️ 重命名</div>`);
  if (isCloudOnly) items.push(`<div class="ctx-item" data-act="download">⬇️ 从云端下载</div>`);
  else items.push(`<div class="ctx-item" data-act="upload">⬆️ 上传到云端</div>`);
  items.push(`<div class="ctx-sep"></div>`);
  items.push(`<div class="ctx-item danger" data-act="delete">🗑 删除(二次确认)</div>`);
  menu.innerHTML = items.join("");
  menu.classList.remove("hidden");
  const mw = 190, mh = menu.children.length * 34 + 10;
  let x = ev.clientX, y = ev.clientY;
  if (x + mw > window.innerWidth) x = window.innerWidth - mw - 6;
  if (y + mh > window.innerHeight) y = window.innerHeight - mh - 6;
  menu.style.left = x + "px"; menu.style.top = y + "px";
}
function closeCtxMenu() { $("ctx-menu").classList.add("hidden"); }

$("ctx-menu").addEventListener("click", async (ev) => {
  const item = ev.target.closest(".ctx-item");
  if (!item) return;
  const act = item.dataset.act;
  const path = ctxTarget;
  closeCtxMenu();
  if (act === "open") {
    const clean = path.replace("cloud:", "");
    openNote(clean).catch(e => toast(String(e)));
  } else if (act === "rename") {
    const nn = prompt("输入新名称", fileName(path));
    if (!nn) return;
    try {
      const next = await invoke("rename_note", { relativePath: path, newName: nn });
      if (state.current === path) state.current = next;
      await refreshTree();
    } catch (e) { toast(String(e)); }
  } else if (act === "upload") {
    toast("上传中…");
    try {
      await invoke("upload_to_cloud", { name: fileName(path) });
      toast("已上传到云端");
      await refreshTree();
    } catch (e) { toast("上传失败: " + String(e)); }
  } else if (act === "download") {
    const clean = path.replace("cloud:", "");
    toast("下载中…");
    try {
      const d = await invoke("download_from_cloud", { name: fileName(clean) });
      await refreshTree();
      openNote(d || clean).catch(() => {});
      toast("已下载到本地");
    } catch (e) { toast("下载失败: " + String(e)); }
  } else if (act === "delete") {
    // 二次确认: 弹出对话框, 点"确定删除"才执行
    showConfirm(path);
  }
});

function showConfirm(path) {
  $("confirm-text").textContent = `确定要删除「${fileName(path)}」吗？删除后同步将影响云端和其他设备。`;
  $("confirm-dialog").classList.remove("hidden");
  $("confirm-ok").onclick = async () => {
    $("confirm-dialog").classList.add("hidden");
    try {
      await invoke("delete_path", { relativePath: path, confirmCloudDelete: true });
      if (state.current === path) { state.current = null; editor.value = ""; editor.disabled = true; titleInput.value = ""; titleInput.disabled = true; $("#empty").classList.remove("hidden"); }
      await refreshTree();
      toast("已删除");
    } catch (e) { toast(String(e)); }
  };
}
$("confirm-cancel").onclick = () => $("confirm-dialog").classList.add("hidden");

// ---------- 云端列表拉取 ----------
async function refreshCloudList() {
  try { state.cloudItems = await invoke("list_cloud"); } catch { state.cloudItems = []; }
}

// ---------- 三态合并文件树(🔗双端 ☁️仅云端 💻仅本地) ----------
async function refreshTree() {
  await refreshCloudList().catch(() => {});
  state.tree = await invoke("list_tree");
  renderMergedTree();
  $("#empty").classList.toggle("hidden", !!state.current);
}

function collectLocalNames(items, m) {
  for (const it of items) {
    if (it.kind === "file") m.set(it.name, true);
    if (it.children) collectLocalNames(it.children, m);
  }
}

function renderMergedTree() {
  const localNames = new Set();
  collectLocalNames(state.tree, localNames);
  const all = [];
  const seen = new Set();
  // 云端文件优先(含双端判定)
  for (const c of state.cloudItems) {
    const hasLocal = localNames.has(c.name);
    all.push({ name: c.name, state: hasLocal ? "dual" : "remote" });
    seen.add(c.name);
  }
  // 本地独有
  for (const n of localNames) {
    if (!seen.has(n)) all.push({ name: n, state: "local" });
  }
  all.sort((a, b) => b.name.localeCompare(a.name, "zh"));
  const ICONS = { dual: "🔗", remote: "☁️", local: "💻" };
  $("#tree").innerHTML = all.map(f =>
    `<button class="tree-row file ${f.state === "remote" ? "cloud-only" : ""}" data-file="${f.state === "remote" ? "cloud:" : ""}${escapeHtml(f.name)}" data-state="${f.state}"><span class="file-icon">${ICONS[f.state]}</span><span>${escapeHtml(f.name.replace(/\.md$/, ""))}</span></button>`
  ).join("") || `<div class="no-results">空目录</div>`;
}

// ---------- 确认对话框 ----------
function confirmDialog(text) {
  return new Promise(resolve => {
    $("confirm-text").textContent = text;
    $("confirm-dialog").classList.remove("hidden");
    $("confirm-ok").onclick = () => { $("confirm-dialog").classList.add("hidden"); resolve(true); };
    $("confirm-cancel").onclick = () => { $("confirm-dialog").classList.add("hidden"); resolve(false); };
  });
}

// ---------- 编辑器核心 ----------
function escapeHtml(s) {
  return String(s).replace(/[&<>"']/g, c => ({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}[c]));
}
function fileName(path) { return path.split(/[\\/]/).pop(); }
function setSaveState(text, cls) {
  const el = $("saveState");
  el.innerHTML = `<i></i>${text}`;
  el.className = "save-state" + (cls ? " " + cls : "");
}
async function openNote(path) {
  if (state.dirty) await saveCurrent();
  const data = await invoke("read_note", { relativePath: path });
  state.current = path; state.dirty = false;
  const titleInput = $("noteTitle"); const editor = $("editor");
  titleInput.value = fileName(path); titleInput.disabled = false;
  editor.value = data.content; editor.disabled = false;
  $("#breadcrumb").textContent = path.replaceAll("/", " / ");
  $("#docMeta").textContent = `${path.toLowerCase().endsWith(".md") ? "Markdown 源文本" : "纯文本"} · UTF-8`;
  $("#fileType").textContent = path.split(".").pop().toUpperCase();
  $("#empty").classList.add("hidden");
  await refreshTree(); updateCounts(); setSaveState("本地已保存");
}
const editorEl = $("editor");
const titleInput = $("noteTitle");
async function saveCurrent() {
  if (!state.current || !state.dirty) return;
  clearTimeout(state.saveTimer);
  setSaveState("正在保存…", "busy");
  try {
    await invoke("write_note", { relativePath: state.current, content: editorEl.value });
    state.dirty = false; setSaveState("本地已保存"); updateCounts();
  } catch (e) { setSaveState("保存失败", "error"); toast(String(e)); throw e; }
}
function scheduleSave() {
  state.dirty = true; setSaveState("有未保存修改", "busy");
  clearTimeout(state.saveTimer);
  state.saveTimer = setTimeout(() => saveCurrent().catch(() => {}), 500);
  updateCounts();
}
function updateCounts() {
  const t = editorEl.value;
  $("#counts").textContent = `${t.length} 字 · ${t.split("\n").length} 行`;
}
async function createNote() {
  const name = prompt("笔记名称（可带 .txt 或 .md）", "未命名笔记.md");
  if (!name) return;
  try { const p = await invoke("create_note", { name }); await refreshTree(); await openNote(p); editorEl.focus(); }
  catch (e) { toast(String(e)); }
}
$("#tree").addEventListener("click", async ev => {
  const f = ev.target.closest("[data-file]");
  if (f) {
    const fp = f.dataset.file;
    if (fp.startsWith("cloud:")) {
      // 云端-only 文件: 先按需下载再打开
      toast("从云端下载中…");
      try {
        const rn = fp.replace("cloud:", "");
        const data = await invoke("download_from_cloud", { name: rn });
        await refreshTree();
        openNote(rn.replace(/\.md$/, "")).catch(() => {});
        toast("已下载: " + rn);
      } catch (e) { toast(String(e)); }
      return;
    }
    openNote(fp).catch(e => toast(String(e)));
    return;
  }
  const d = ev.target.closest("[data-folder]");
  if (d) { const c = document.querySelector(`[data-children="${CSS.escape(d.dataset.folder)}"]`); c?.classList.toggle("collapsed"); d.classList.toggle("closed"); }
});
$("#tree").addEventListener("contextmenu", ev => {
  ev.preventDefault();
  const f = ev.target.closest("[data-file]"); if (f) openCtxMenu(ev, f.dataset.file, "file");
  const d = ev.target.closest("[data-folder]"); if (d) openCtxMenu(ev, d.dataset.folder, "directory");
});
editorEl.addEventListener("input", scheduleSave);
titleInput.addEventListener("change", async () => {
  if (!state.current) return;
  const n = titleInput.value.trim(); if (!n) return;
  const old = state.current;
  try { const p = await invoke("rename_path", { relativePath: old, newName: n }); state.current = p; await refreshTree(); $("#breadcrumb").textContent = p; }
  catch (e) { toast(String(e)); titleInput.value = fileName(old); }
});
$("#newNote").onclick = createNote; $("#emptyNew").onclick = createNote;
$("#saveBtn").onclick = () => saveCurrent().catch(() => {});
$("#toggleSidebar").onclick = () => $("#sidebar").classList.toggle("collapsed");
$("#findBtn").onclick = () => { const q = prompt("查找当前笔记"); if (!q) return; const i = editorEl.value.indexOf(q); if (i >= 0) { editorEl.focus(); editorEl.setSelectionRange(i, i + q.length); } else toast("未找到"); };
document.addEventListener("keydown", e => {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") { e.preventDefault(); saveCurrent().catch(() => {}); }
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "n") { e.preventDefault(); createNote(); }
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "b") { e.preventDefault(); $("#sidebar").classList.toggle("collapsed"); }
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") { e.preventDefault(); $("#search").focus(); }
  if (e.key === "Escape") closeCtxMenu();
  if (e.key === "Tab" && document.activeElement === editorEl) { e.preventDefault(); const a = editorEl.selectionStart, b = editorEl.selectionEnd; editorEl.setRangeText("    ", a, b, "end"); scheduleSave(); }
});
document.addEventListener("click", ev => {
  if (!ev.target.closest("#ctx-menu")) closeCtxMenu();
});
$("#search").addEventListener("input", e => {
  clearTimeout(state.searchTimer);
  const q = e.target.value.trim();
  state.searchTimer = setTimeout(async () => {
    if (!q) { refreshTree(); return; }
    try {
      const results = await invoke("search_notes", { query: q });
      $("#tree").innerHTML = results.map(r => `<button class="tree-row file" data-file="${escapeHtml(r.path)}"><span class="file-icon">⌕</span><span>${escapeHtml(r.name)}</span><small>${escapeHtml(r.snippet || "")}</small></button>`).join("") || `<div class="no-results">没有找到匹配笔记</div>`;
    } catch (err) { toast(String(err)); }
  }, 180);
});
$("#settingsOpen").onclick = openSettings;
$("#modalClose").onclick = () => $("#modal").classList.add("hidden");
$("#modal").addEventListener("click", e => { if (e.target.id === "modal") $("#modal").classList.add("hidden"); });
async function openSettings() {
  const s = await invoke("get_settings"); state.settings = s;
  $("#rootPath").value = s.notes_root;
  $("#giteeOwner").value = s.gitee_owner || "";
  $("#giteeRepo").value = s.gitee_repo || "";
  $("#giteeBranch").value = s.gitee_branch || "master";
  $("#giteePath").value = s.gitee_path || "notes";
  $("#giteeToken").value = "";
  $("#modal").classList.remove("hidden");
}
$("#chooseRoot").onclick = async () => { const p = await invoke("choose_notes_folder"); if (p) $("#rootPath").value = p; };
$("#saveSettings").onclick = async () => {
  try {
    await invoke("save_settings", { settings: {
      ...state.settings, notes_root: $("#rootPath").value,
      gitee_owner: $("#giteeOwner").value.trim(), gitee_repo: $("#giteeRepo").value.trim(),
      gitee_branch: $("#giteeBranch").value.trim() || "master", gitee_path: $("#giteePath").value.trim() || "notes"
    }, token: $("#giteeToken").value || null });
    $("#giteeToken").value = ""; $("#settingsMessage").textContent = "设置已保存。";
    $("#cloudLabel").textContent = $("#giteeRepo").value ? "Gitee 已配置" : "本地模式";
    $("#cloudSub").textContent = $("#giteeRepo").value ? `${$("#giteeOwner").value}/${$("#giteeRepo").value}` : "尚未配置 Gitee";
    toast("设置已保存");
  } catch (e) { toast(String(e)); }
};
$("#testGitee").onclick = async () => {
  $("#settingsMessage").textContent = "正在测试连接…";
  try { const r = await invoke("test_gitee_connection", { token: $("#giteeToken").value || null }); $("#settingsMessage").textContent = r; toast("Gitee 连接成功"); }
  catch (e) { $("#settingsMessage").textContent = "连接失败：" + String(e); }
};
async function syncNow() {
  if (state.syncBusy) { toast("同步正在进行"); return; }
  if (state.dirty) await saveCurrent();
  state.syncBusy = true; $("#syncStatus").textContent = "正在同步…";
  try { const r = await invoke("sync_now"); $("#syncStatus").textContent = r; toast(r); }
  catch (e) { $("#syncStatus").textContent = "同步失败"; toast("同步失败：" + String(e)); }
  finally { state.syncBusy = false; }
}
$("#syncNow").onclick = syncNow;
listen("sync-status", e => { $("#syncStatus").textContent = e.payload; });
listen("tree-changed", () => refreshTree().catch(() => {}));
listen("app-before-close", async () => { try { await saveCurrent(); await invoke("confirm_close"); } catch (e) { toast("保存失败，已阻止关闭：" + String(e)); } });
async function init() {
  try {
    await invoke("initialize");
    const s = await invoke("get_settings"); state.settings = s;
    $("#cloudLabel").textContent = s.gitee_repo ? "Gitee 已配置" : "本地模式";
    $("#cloudSub").textContent = s.gitee_repo ? `${s.gitee_owner}/${s.gitee_repo}` : "尚未配置 Gitee";
    await refreshTree();
    if (s.last_opened) { try { await openNote(s.last_opened); } catch {} }
    if (s.startup_sync && s.gitee_repo) setTimeout(() => syncNow(), 900);
  } catch (e) { toast("初始化失败：" + String(e)); }
}
init();
