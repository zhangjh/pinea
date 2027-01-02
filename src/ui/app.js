/* Pinea shell UI — vanilla ES module, no build step. */
const { invoke, listen } = window.__PINEA__;

const IS_MAC = /Mac/i.test(navigator.platform || navigator.userAgent || '');
const MOD = () => (IS_MAC ? '⌘' : 'Ctrl');
const ALT = () => (IS_MAC ? '⌥' : 'Alt');
// Cmd+H is the macOS "hide app" shortcut, so history uses Cmd+Y there.
const HIST_KEY = () => (IS_MAC ? '⌘ Y' : 'Ctrl H');

/* ------------------------------------------------------------------ */
/* Icons                                                               */
/* ------------------------------------------------------------------ */
const svg = (inner, vb = '0 0 24 24') =>
  `<svg class="ico" viewBox="${vb}" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${inner}</svg>`;

const ICONS = {
  logo: svg('<g transform="translate(512,510) scale(1.41) translate(-512,-494)">' +
    '<path d="M272.3 547.9 A252.0 252.0 0 1 1 409.5 700.2 A51.0 51.0 0 0 1 451.0 607.0 A150.0 150.0 0 1 0 369.3 516.4 C391.3 604.4 342.0 660.0 298.0 770.0 C282.0 654.0 250.3 459.9 272.3 547.9 Z" fill="currentColor" stroke="none"/>' +
    '<path d="M450.0 550.0 Q576.2 510.4 646.0 398.0 Q510.0 425.0 450.0 550.0 Z" fill="#a8d6b3" stroke="none"/></g>', '0 0 1024 1024'),
  chevD: svg('<path d="M6 9l6 6 6-6"/>'),
  chevR: svg('<path d="M9 6l6 6-6 6"/>'),
  chevU: svg('<path d="M6 15l6-6 6 6"/>'),
  plus: svg('<path d="M12 5v14M5 12h14"/>'),
  x: svg('<path d="M6 6l12 12M18 6L6 18"/>'),
  winMin: svg('<path d="M5 12h14"/>'),
  winMax: svg('<rect x="5.5" y="5.5" width="13" height="13" rx="1.5"/>'),
  search: svg('<circle cx="11" cy="11" r="6.5"/><path d="M20 20l-4.2-4.2"/>'),
  lock: svg('<rect x="5" y="11" width="14" height="9" rx="2.5"/><path d="M8 11V8a4 4 0 018 0v3"/>'),
  globe: svg('<circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5c2.6 2.4 3.9 5.2 3.9 8.5s-1.3 6.1-3.9 8.5c-2.6-2.4-3.9-5.2-3.9-8.5S9.4 5.9 12 3.5z"/>'),
  back: svg('<path d="M15 5l-7 7 7 7"/>'),
  fwd: svg('<path d="M9 5l7 7-7 7"/>'),
  reload: svg('<path d="M20 12a8 8 0 10-2.3 5.6"/><path d="M20 5v5h-5"/>'),
  sidebar: svg('<rect x="3.5" y="4.5" width="17" height="15" rx="3"/><path d="M9.5 4.5v15"/>'),
  find: svg('<circle cx="10.5" cy="10.5" r="5.5"/><path d="M15 15l4.5 4.5"/><path d="M8.5 10.5h4"/>'),
  download: svg('<path d="M12 4v10"/><path d="M8 10.5l4 4 4-4"/><path d="M5 19h14"/>'),
  ai: svg('<path d="M11 4l1.9 5.1L18 11l-5.1 1.9L11 18l-1.9-5.1L4 11l5.1-1.9L11 4z"/><path d="M18.5 15.5l.7 1.8 1.8.7-1.8.7-.7 1.8-.7-1.8-1.8-.7 1.8-.7.7-1.8z"/>'),
  chat: svg('<path d="M5 6.5A2.5 2.5 0 017.5 4h9A2.5 2.5 0 0119 6.5v7a2.5 2.5 0 01-2.5 2.5H11l-4 3v-3H7.5A2.5 2.5 0 015 13.5v-7z"/><path d="M8.5 9h7M8.5 12h4.5"/>'),
  send: svg('<path d="M4.5 12L20 4.5 13.5 20l-2.6-6.4L4.5 12z"/><path d="M10.9 13.6L20 4.5"/>'),
  gear: svg('<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 00.33 1.82l.06.06a2 2 0 11-2.83 2.83l-.06-.06a1.65 1.65 0 00-1.82-.33 1.65 1.65 0 00-1 1.51V21a2 2 0 11-4 0v-.09A1.65 1.65 0 009 19.4a1.65 1.65 0 00-1.82.33l-.06.06a2 2 0 11-2.83-2.83l.06-.06a1.65 1.65 0 00.33-1.82 1.65 1.65 0 00-1.51-1H3a2 2 0 110-4h.09A1.65 1.65 0 004.6 9a1.65 1.65 0 00-.33-1.82l-.06-.06a2 2 0 112.83-2.83l.06.06A1.65 1.65 0 009 4.6h.09A1.65 1.65 0 0010 3.09V3a2 2 0 114 0v.09a1.65 1.65 0 001 1.51 1.65 1.65 0 001.82-.33l.06-.06a2 2 0 112.83 2.83l-.06.06A1.65 1.65 0 0019.4 9v.09a1.65 1.65 0 001.51 1H21a2 2 0 110 4h-.09a1.65 1.65 0 00-1.51 1z"/>'),
  pin: svg('<path d="M9 4h6l-1 5 3 3v2H7v-2l3-3-1-5z"/><path d="M12 14v6"/>'),
  pinFill: svg('<path d="M9 4h6l-1 5 3 3v2H7v-2l3-3-1-5z" fill="currentColor"/><path d="M12 14v6"/>'),
  star: svg('<path d="M12 4l2.4 5 5.4.7-4 3.8 1 5.4L12 16.3 7.2 18.9l1-5.4-4-3.8 5.4-.7L12 4z"/>'),
  starFill: svg('<path d="M12 4l2.4 5 5.4.7-4 3.8 1 5.4L12 16.3 7.2 18.9l1-5.4-4-3.8 5.4-.7L12 4z" fill="currentColor"/>'),
  moon: svg('<path d="M19 14.5A7.5 7.5 0 019.5 5a7.5 7.5 0 109.5 9.5z"/>'),
  archive: svg('<rect x="3.5" y="4.5" width="17" height="4.5" rx="1.5"/><path d="M5 9v9a2 2 0 002 2h10a2 2 0 002-2V9"/><path d="M10 13h4"/>'),
  trash: svg('<path d="M4.5 7h15"/><path d="M9.5 7V5h5v2"/><path d="M6.5 7l.8 12a2 2 0 002 1.8h5.4a2 2 0 002-1.8l.8-12"/>'),
  edit: svg('<path d="M4 20l4.2-1L19 8.2 15.8 5 5 15.8 4 20z"/><path d="M13.8 7l3.2 3.2"/>'),
  folder: svg('<path d="M3.5 7.5a2 2 0 012-2h4l2 2.2h7a2 2 0 012 2V17a2 2 0 01-2 2h-13a2 2 0 01-2-2V7.5z"/>'),
  layers: svg('<path d="M12 4l8 4-8 4-8-4 8-4z"/><path d="M4 12l8 4 8-4"/><path d="M4 16l8 4 8-4"/>'),
  external: svg('<path d="M13 5h6v6"/><path d="M19 5l-8 8"/><path d="M17 14v4a1.5 1.5 0 01-1.5 1.5h-10A1.5 1.5 0 014 18V8a1.5 1.5 0 011.5-1.5H9"/>'),
  gauge: svg('<path d="M4.5 16.5a8.5 8.5 0 1115 0"/><path d="M12 13l4-4"/><circle cx="12" cy="13.5" r="1.4" fill="currentColor" stroke="none"/>'),
  info: svg('<circle cx="12" cy="12" r="8.5"/><path d="M12 11v5"/><circle cx="12" cy="8" r=".9" fill="currentColor" stroke="none"/>'),
  check: svg('<path d="M5 12.5l4.5 4.5L19 7.5"/>'),
  alert: svg('<path d="M12 4l9 15.5H3L12 4z"/><path d="M12 10v4"/><circle cx="12" cy="16.6" r=".9" fill="currentColor" stroke="none"/>'),
  clock: svg('<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>'),
  doc: svg('<path d="M7 3.5h7l4 4V20a1.5 1.5 0 01-1.5 1.5h-9.5A1.5 1.5 0 015 20V5a1.5 1.5 0 012-1.5z"/><path d="M14 3.5V8h4"/>'),
  dot: svg('<circle cx="12" cy="12" r="3" fill="currentColor" stroke="none"/>'),
  code: svg('<path d="M8.5 7l-4 5 4 5"/><path d="M15.5 7l4 5-4 5"/><path d="M13.5 5l-3 14"/>'),
  camera: svg('<rect x="3.5" y="7" width="12" height="10" rx="2.2"/><path d="M15.5 10.5l5-3v9l-5-3z"/>'),
  mic: svg('<rect x="9" y="3.5" width="6" height="10.5" rx="3"/><path d="M5.5 11.5a6.5 6.5 0 0013 0"/><path d="M12 18v2.5"/>'),
  location: svg('<path d="M12 21s6.5-5.4 6.5-11a6.5 6.5 0 10-13 0c0 5.6 6.5 11 6.5 11z"/><circle cx="12" cy="10" r="2.4"/>'),
  eyeOff: svg('<path d="M3 3l18 18"/><path d="M10.6 5.2A9.8 9.8 0 0112 5c5 0 8.5 4.5 9.7 7a12.6 12.6 0 01-2.9 3.4M6.6 6.9A12.4 12.4 0 002.3 12c1.2 2.5 4.7 7 9.7 7 1.5 0 2.9-.4 4.1-1"/><path d="M9.9 9.9a3 3 0 104.2 4.2"/>'),
  eye: svg('<path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z"/><circle cx="12" cy="12" r="3"/>'),
  key: svg('<circle cx="8" cy="15.5" r="3.5"/><path d="M10.5 13L19 4.5"/><path d="M15.5 8l3 3"/><path d="M12.5 11l2 2"/>'),
  copy: svg('<rect x="8.5" y="8.5" width="11" height="11" rx="2"/><path d="M5.5 15.5h-.5a1.5 1.5 0 01-1.5-1.5V5.5A1.5 1.5 0 015 4h8.5A1.5 1.5 0 0115 5.5v.5"/>'),
};

/* ------------------------------------------------------------------ */
/* Utilities                                                           */
/* ------------------------------------------------------------------ */
const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));
const esc = (s) =>
  String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

/* Docked DevTools title bar (Windows): Rust positions the overlay via
 * window.__pineaDockBar(rect | null). It lives in the shell webview because
 * WebView2's DirectComposition surface covers Pinea-owned GDI windows. */
window.__pineaDockBar = (g) => {
  const el = document.getElementById('devtools-bar');
  if (!el) return;
  if (!g) {
    el.hidden = true;
    return;
  }
  if (!el.firstChild) {
    el.innerHTML = `<span class="devtools-bar-title">开发者工具</span>` +
      `<button class="devtools-bar-close" data-action="close-devtools" title="关闭开发者工具" aria-label="关闭开发者工具">${ICONS.x}</button>`;
  }
  el.hidden = false;
  el.style.left = `${g.left}px`;
  el.style.top = `${g.top}px`;
  el.style.width = `${g.width}px`;
  el.style.height = `${g.height}px`;
};

const STATE_LABEL = { live: '活跃', preload: '预载', warm: '温存', cold: '冷存', archived: '归档' };
const ENGINE_LABEL = { bing: '必应', google: 'Google', duckduckgo: 'DuckDuckGo', baidu: '百度' };
// Font-size tiers; must match db::normalize_font_size / font_px_of. The Rust
// side turns the tier into shell-webview zoom and page-webview zoom scale, so
// both the app UI and web content render body text at the chosen px size
// (small 14 / standard 16 / large 18 / larger 20); "standard" is the default.
const FONT_TIERS = [
  ['small', '小', 14],
  ['standard', '标准', 16],
  ['large', '大', 18],
  ['larger', '更大', 20],
];

function hostOf(url) {
  try {
    return new URL(url).hostname;
  } catch (e) {
    return '';
  }
}

function fmtRel(ts) {
  if (!ts) return '';
  const diff = Math.max(0, Date.now() - ts);
  const s = Math.floor(diff / 1000);
  if (s < 60) return '刚刚';
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} 分钟前`;
  const h = Math.floor(m / 60);
  if (h < 24) return `${h} 小时前`;
  const d = Math.floor(h / 24);
  if (d === 1) return '昨天';
  if (d < 7) return `${d} 天前`;
  const dt = new Date(ts);
  return `${dt.getMonth() + 1} 月 ${dt.getDate()} 日`;
}

function fmtIdle(secs) {
  secs = Math.max(0, Math.floor(secs || 0));
  if (secs < 60) return `${secs} 秒`;
  if (secs < 3600) return `${Math.floor(secs / 60)} 分 ${secs % 60} 秒`;
  return `${Math.floor(secs / 3600)} 小时 ${Math.floor((secs % 3600) / 60)} 分`;
}

function fmtSize(mb) {
  if (mb >= 1024) return `${(mb / 1024).toFixed(mb % 1024 === 0 ? 0 : 1)} GB`;
  return `${Math.round(mb)} MB`;
}

function hl(text, q) {
  const safe = esc(text || '');
  if (!q) return safe;
  const re = new RegExp(`(${q.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')})`, 'ig');
  return safe.replace(re, '<mark>$1</mark>');
}

function favWrap(node, cls = '') {
  const host = node.domain || hostOf(node.url) || '?';
  const clean = host.replace(/^www\./, '');
  const letter = (clean[0] || '?').toUpperCase();
  const hue = [...host].reduce((a, c) => (a * 31 + c.charCodeAt(0)) % 360, 7);
  // Incognito favicons are never fetched by the shell (normal profile):
  // that request would leak the host and could leave cache traces.
  const favicon = node.incognito ? '' : node.favicon || (host ? `https://${host}/favicon.ico` : '');
  const img = favicon ? `<img src="${esc(favicon)}" alt="" draggable="false">` : '';
  return `<span class="fav-wrap ${cls}">${img}<span class="fav-fallback" style="--h:${hue}">${esc(letter)}</span></span>`;
}

document.addEventListener(
  'error',
  (e) => {
    const t = e.target;
    if (t && t.tagName === 'IMG' && t.parentElement && t.parentElement.classList.contains('fav-wrap')) {
      t.parentElement.classList.add('err');
    }
  },
  true
);

/* ------------------------------------------------------------------ */
/* State                                                               */
/* ------------------------------------------------------------------ */
const S = {
  snap: null,
  overlay: null, // 'omnibox' | 'budget' | 'settings' | 'ai' | 'downloads' | 'history' | 'confirm' | 'tabs' | 'permission' | 'vault'
  wsMenuOpen: false,
  wsCreating: false,
  renamingGroup: null,
  recentOpen: true,
  // 同站折叠：已展开的 `group_id|host` 键集合；默认全部折叠。
  siteFolds: new Set(),
  history: { query: '', items: [], total: 0, loading: false, seq: 0 },
  omniQuery: '',
  // 地址栏里刚提交、但主框架还没提交（commit）的地址：{ tabId, from, url, at }。
  // Rust 侧只在主框架提交时才更新 tab.url，这之前的状态推送会把地址栏
  // 刷回旧地址，所以加载期间先用用户输入的内容顶住。
  addrPending: null,
  omniItems: [],
  omniItemsFor: '', // trimmed query S.omniItems was built for
  omniSel: 0,
  tabSections: [],
  tabItems: [],
  tabSel: 0,
  find: { open: false, query: '', count: 0, index: -1 },
  confirmData: null,
  permQueue: [],
  permCurrent: null,
  ctxItems: [],
  dragId: null,
  wlDraft: '',
  // Default-browser integration state; null until the first status read.
  defaultBrowser: null,
  // Chrome 书签/历史探测结果；null 表示尚未读取（见 importCardHtml）。
  chromeImport: null,
  // 启动提示（侧栏底部卡片）是否正在显示。
  dbPrompt: false,
  // 内置密码保险库（P1-6）的界面状态；明文只短暂驻留在内存中，关闭面板即清空。
  sync: { status: null, busy: false, msg: '', draft: null },
  vault: {
    status: null, // VaultStatus | null（尚未读取）
    entries: [],
    view: 'list', // list | form | generator | security | transfer
    query: '',
    draft: null,
    showPass: false,
    confirmDelete: null,
    gen: { length: 20, upper: true, lower: true, digits: true, symbols: true, value: '' },
    genReturn: 'list', // generator 「返回」回到哪里：list | form
    totp: {}, // entry id -> { code, remaining, period, at }
    totpFetching: new Set(),
    totpFail: {}, // entry id -> 上次取码失败的时间戳
    authMode: 'password', // password | recovery
    retryUntil: 0, // 连续失败退避截止时间戳
    pendingFill: false, // 解锁成功后自动填充当前页面（页面下拉请求解锁）
    unlockHost: '',
    recoveryCode: '',
    recoveryTitle: '',
    confirmRegen: false,
    importFile: null, // { name, content, encrypted }
    importResult: null,
    exportPath: '',
    busy: false,
    timer: null,
    pendingSave: null, // 解锁后要保存的凭据 token（页面右上角保存提示触发）
  },
  // AI 全局配置浮层状态（P1-1）：status 来自 ai_status，流式输出经 ai-stream 事件累积。
  ai: { status: null, streaming: false, streamId: null, seq: 0, output: '' },
  // AI 页面理解面板（P1-3）：右侧对话面板、当前页上下文、划词动作与表格卡片。
  aiPanel: {
    open: false,
    messages: [],
    busy: false,
    runId: 0,
    streamId: null,
    streamMsgId: null,
    seq: 0,
    sessionKey: '',
    ctx: null,
    resetAfter: false,
    forceScroll: false,
  },
  // 任务代理（P1-2）：面板「任务」模式的目标、步骤时间线与人机确认状态。
  // 运行态按标签隔离：tabs 缓存每个标签的任务进度，tabTasks 缓存该标签的历史任务。
  agent: {
    mode: 'chat',
    goal: '',
    taskId: '',
    tabId: '',
    running: false,
    waiting: false,
    steps: [],
    confirm: null,
    status: '',
    summary: '',
    error: '',
    // 多标签任务：本次任务的标签清单（t1..tN）与当前工作标签。
    taskTabs: [],
    taskTabCur: '',
    // 全局运行指针：任务静默执行时用户可能停在其他标签，靠它保留「后台在跑」的
    // 状态、当前任务标签与待确认项（不随按标签的会话缓存切换而丢失）。
    run: null,
    tabs: {},
    tabTasks: {},
    historyOpen: false,
    history: [],
    historyDetail: null,
    historyStepsOpen: false,
  },
  // 手动数据清理：仅用户触发，不设自动裁剪。
  dataClean: {
    scope: 'all',
    cache: true,
    siteData: false,
    history: true,
    agentTasks: true,
    busy: false,
  },
  // 应用内更新状态；null 表示还没读到（见 aboutCardHtml / syncUpdateBadge）。
  update: null,
  updateReadyToasted: false,
  // 下载中进度：id -> { received, speed }，由 download-progress 事件推送。
  dlProgress: {},
  toasts: [],
  toastSeq: 0,
};

function allNodes() {
  const s = S.snap;
  if (!s) return [];
  const out = [];
  for (const g of s.groups) for (const n of g.nodes) out.push(n);
  return out;
}

function findNode(id) {
  const s = S.snap;
  if (!s) return null;
  for (const g of s.groups) for (const n of g.nodes) if (n.id === id) return n;
  for (const n of s.pinned) if (n.id === id) return n;
  return null;
}

function activeNode() {
  return S.snap && S.snap.active_tab ? findNode(S.snap.active_tab) : null;
}

const INCOGNITO_WS = '__incognito__';
function inIncognito() {
  return !!S.snap && S.snap.active_workspace === INCOGNITO_WS;
}

function sidebarPx() {
  return S.snap && S.snap.settings.sidebar_collapsed ? 0 : 288;
}

/* ------------------------------------------------------------------ */
/* Sidebar                                                             */
/* ------------------------------------------------------------------ */
function overMemoryBudget(b) {
  return b.memory_budget_mb > 0 && b.total_mb > b.memory_budget_mb;
}

function budgetChipHtml(s) {
  const b = s.budget;
  const pct = Math.min(100, b.cap ? (b.loaded / b.cap) * 100 : 0);
  const over = b.loaded > b.cap || overMemoryBudget(b);
  return `<button class="budget-chip ${over ? 'over' : ''}" data-action="open-budget" title="资源与预算 (${MOD()}⇧M)">
    <div class="chip-top">
      <span class="chip-mem"><span class="live-pip"></span>${Math.round(b.total_mb)} MB</span>
      <span class="chip-load">${b.loaded} / ${b.cap} 已加载</span>
    </div>
    <div class="chip-meter"><i style="width:${pct}%"></i></div>
    <div class="chip-sub">活跃 ${b.live} · 温存 ${b.warm} · 冷存 ${b.cold} · 归档 ${b.archived}</div>
  </button>`;
}

function pinTileHtml(n, activeId) {
  return `<button class="pin-tile state-${n.state} ${n.id === activeId ? 'active' : ''}" data-action="activate" data-id="${n.id}" data-ctx="tab" title="${esc(n.title)}">
    ${favWrap(n, 'lg')}<span class="pin-dot"></span>
  </button>`;
}

function tabRowHtml(n, depth, activeId) {
  const flags = [];
  if (n.incognito) flags.push(`<span class="flag-incognito" title="无痕标签：关闭后不留记录">${ICONS.eyeOff}</span>`);
  if (n.pinned) flags.push(`<span class="flag-pin" title="固定">${ICONS.pinFill}</span>`);
  if (n.retained) flags.push(`<span class="flag-keep" title="已收藏：关闭后归档保留">${ICONS.starFill}</span>`);
  const status = n.loading ? '<span class="spinner"></span>' : '<span class="state-dot"></span>';
  return `<div class="tab-row state-${n.state} ${n.id === activeId ? 'active' : ''} ${depth ? 'child' : ''}"
      style="--depth:${depth || 1}"
      draggable="${n.incognito ? 'false' : 'true'}" data-action="activate" data-id="${n.id}" data-ctx="tab" data-group="${n.group_id}">
    ${favWrap(n)}
    <span class="tab-title">${esc(n.title || n.domain || n.url)}</span>
    <span class="tab-flags">${flags.join('')}</span>
    <span class="tab-status">${status}</span>
    <button class="tab-close" data-action="close-tab" data-id="${n.id}" title="${n.state === 'archived' ? '从归档移除' : `关闭 (${MOD()}W)`}">${ICONS.x}</button>
  </div>`;
}

function folderRowHtml(n, depth, count) {
  return `<div class="tab-row folder state-archived ${depth ? 'child' : ''}"
      style="--depth:${depth || 1}"
      data-action="toggle-folder" data-id="${n.id}" data-ctx="folder" data-group="${n.group_id}"
      title="${esc(n.title)} · ${count} 个书签">
    <span class="folder-chev">${n.collapsed ? ICONS.chevR : ICONS.chevD}</span>
    <span class="folder-ico">${ICONS.folder}</span>
    <span class="tab-title">${esc(n.title)}</span>
    <span class="tab-status"><span class="folder-count">${count}</span></span>
    <button class="tab-close" data-action="delete-folder" data-id="${n.id}" title="删除目录">${ICONS.x}</button>
  </div>`;
}

function siteFoldRowHtml(domain, count, expanded, key) {
  return `<div class="tab-row folder site-fold"
      data-action="toggle-site-fold" data-key="${esc(key)}"
      title="${esc(domain)} · ${count} 个同站标签，点击${expanded ? '折叠' : '展开'}">
    <span class="folder-chev">${expanded ? ICONS.chevD : ICONS.chevR}</span>
    <span class="folder-ico">${ICONS.layers}</span>
    <span class="tab-title">${esc(domain)}</span>
    <span class="tab-status"><span class="folder-count">${count}</span></span>
  </div>`;
}

function groupHtml(g, activeId) {
  const nodes = g.nodes;
  const idSet = new Set(nodes.map((n) => n.id));
  const children = new Map();
  const roots = [];
  for (const n of nodes) {
    const pid = n.parent_id && idSet.has(n.parent_id) && n.parent_id !== n.id ? n.parent_id : null;
    if (pid) {
      if (!children.has(pid)) children.set(pid, []);
      children.get(pid).push(n);
    } else {
      roots.push(n);
    }
  }
  // 目录行右侧显示其中的书签数（含更深层目录），环引用时直接截断。
  const leafCount = new Map();
  const counting = new Set();
  const countLeaves = (n) => {
    if (leafCount.has(n.id)) return leafCount.get(n.id);
    if (counting.has(n.id)) return 0;
    counting.add(n.id);
    let total = n.kind === 'folder' ? 0 : 1;
    for (const c of children.get(n.id) || []) total += countLeaves(c);
    counting.delete(n.id);
    leafCount.set(n.id, total);
    return total;
  };
  const rendered = new Set();
  const rows = [];
  const walk = (n, depth) => {
    if (rendered.has(n.id)) return;
    rendered.add(n.id);
    if (n.kind === 'folder') {
      rows.push(folderRowHtml(n, depth, countLeaves(n)));
      if (n.collapsed) return;
    } else {
      rows.push(tabRowHtml(n, depth, activeId));
    }
    for (const c of children.get(n.id) || []) walk(c, depth + 1);
  };
  // 同站折叠：同一分组内同 host 的多个常驻标签合并为一行，减少重复噪音。
  // 只处理根级普通标签；固定标签、归档/收藏、目录节点不参与。当前标签
  // 所在组强制展开，保证活跃标签始终可见。
  const foldBuckets = new Map();
  for (const n of roots) {
    if (n.kind === 'folder' || n.state === 'archived' || n.pinned || !n.domain) continue;
    if (!foldBuckets.has(n.domain)) foldBuckets.set(n.domain, []);
    foldBuckets.get(n.domain).push(n);
  }
  const foldedKeys = new Set();
  for (const n of roots) {
    const members = foldBuckets.get(n.domain);
    if (!members || members.length < 2 || !members.includes(n)) {
      walk(n, 0);
      continue;
    }
    const key = `${g.id}|${n.domain}`;
    if (foldedKeys.has(key)) continue;
    foldedKeys.add(key);
    const expanded = members.some((m) => m.id === activeId) || S.siteFolds.has(key);
    rows.push(siteFoldRowHtml(n.domain, members.length, expanded, key));
    if (!expanded) continue;
    for (const m of members) walk(m, 1);
  }
  // 不兜底渲染「有父节点但未出现」的节点：它们可能只是被折叠目录隐藏；
  // 真正的环引用数据宁可不显示，也不能把隐藏的子节点提升成根行。

  // 只数真正活跃（用户打开过）的标签：预载和温存不算，与预算面板和绿点同口径。
  const liveCount = nodes.filter((n) => n.state === 'live').length;
  const renaming = S.renamingGroup === g.id;
  const nameHtml = renaming
    ? `<input class="rename-input" data-rename-group="${g.id}" value="${esc(g.name)}" maxlength="40" spellcheck="false" />`
    : `<span class="group-name">${esc(g.name)}</span>`;

  let empty = '';
  if (!nodes.length && g.kind === 'incognito') empty = `<div class="group-empty">还没有无痕标签，在上方输入网址新建。<br/>关闭无痕工作区后，这里的一切都会销毁。</div>`;
  else if (!nodes.length && g.kind === 'inbox') empty = `<div class="group-empty">还没有标签，在上方输入网址新建。</div>`;
  else if (!nodes.length && g.kind === 'archive') empty = `<div class="group-empty">关闭固定的标签、或把标签拖到这里，都会归档保留。</div>`;
  else if (!nodes.length && g.kind === 'bookmarks') empty = `<div class="group-empty">${MOD()}D 收藏的标签和导入的 Chrome 书签会放在这里。</div>`;
  else if (!nodes.length && g.kind === 'custom') empty = `<div class="group-empty">把标签拖到这个分组里。</div>`;

  return `<section class="group kind-${g.kind} ${g.collapsed ? 'collapsed' : ''}" data-group-id="${g.id}">
    <div class="group-head" data-action="toggle-group" data-id="${g.id}" data-ctx="group" data-group-id="${g.id}">
      <span class="chev">${ICONS.chevD}</span>
      ${nameHtml}
      <span class="group-count" title="共 ${nodes.length} 个标签">${nodes.length}</span>
      ${liveCount && liveCount < nodes.length ? `<span class="group-live" title="${liveCount} 个活跃中"><i></i>${liveCount}</span>` : ''}
      <span class="spacer"></span>
      ${g.kind === 'incognito' || g.kind === 'bookmarks' ? '' : `<button class="g-act" data-action="group-menu" data-id="${g.id}" title="分组操作">${ICONS.dot}</button>`}
    </div>
    <div class="group-body" data-group-id="${g.id}">${rows.join('')}${empty}</div>
  </section>`;
}

function recentClosedHtml() {
  const list = (S.snap && S.snap.closed_tabs) || [];
  const open = list.length > 0 && S.recentOpen;
  const rows = list
    .map(
      (t) => `<div class="rc-row" data-action="restore-closed" data-id="${t.id}" title="重新打开 · ${esc(t.url)}">
        ${favWrap({ domain: t.domain, url: t.url })}
        <span class="rc-title">${esc(t.title || t.domain || t.url)}</span>
        <span class="rc-time">${fmtRel(t.closed_at)}</span>
      </div>`
    )
    .join('');
  return `<section class="recent-closed ${open ? 'open' : ''}">
    <div class="rc-head" data-action="toggle-recent">
      <span class="chev">${ICONS.chevD}</span>
      <span class="rc-label">最近关闭</span>
      ${list.length ? `<span class="count">${list.length}</span>` : ''}
      <span class="spacer"></span>
      <button class="rc-all" data-action="open-history" title="浏览全部历史 (${HIST_KEY()})">${ICONS.clock}<span>历史</span></button>
    </div>
    ${open ? `<div class="rc-body">${rows}</div>` : ''}
    ${list.length ? '' : '<div class="rc-empty">关闭标签后可以在这里找回。</div>'}
  </section>`;
}

function wsMenuHtml(s) {
  const rows = s.workspaces
    .map(
      (w) => `<div class="ws-row ${w.id === s.active_workspace ? 'current' : ''} ${w.incognito ? 'incognito' : ''}" data-action="switch-ws" data-id="${w.id}">
        ${w.incognito ? `<span class="ws-eye">${ICONS.eyeOff}</span>` : `<span class="ws-dot" style="opacity:${w.id === s.active_workspace ? 1 : 0.35}"></span>`}
        <span class="ws-name">${esc(w.name)}${w.incognito ? '<span class="ws-sub">关闭后不留记录</span>' : ''}</span>
        ${w.id === s.active_workspace ? `<span style="color:var(--pine);display:grid;place-items:center">${ICONS.check}</span>` : ''}
        ${w.incognito ? `<button class="mini-act" data-action="close-incognito" title="关闭无痕工作区并销毁会话">${ICONS.x}</button>` : s.workspaces.filter((x) => !x.incognito).length > 1 && w.id !== s.active_workspace ? `<button class="mini-act" data-action="delete-ws" data-id="${w.id}" title="删除工作区">${ICONS.trash}</button>` : ''}
      </div>`
    )
    .join('');
  const incognitoEntry = s.incognito_active
    ? ''
    : `<button class="ws-new incognito" data-action="open-incognito">${ICONS.eyeOff}打开无痕工作区<span class="ws-kbd">${MOD()}⇧N</span></button>`;
  const create = S.wsCreating
    ? `<input class="ws-input" data-new-ws placeholder="工作区名称，回车创建" maxlength="24" spellcheck="false" />`
    : `<button class="ws-new" data-action="new-ws">${ICONS.plus}新建工作区</button>`;
  return `<div class="ws-menu">
    <div class="ws-menu-label">工作区</div>
    ${rows}
    <div class="ws-sep"></div>
    ${incognitoEntry}
    ${create}
  </div>`;
}

function renderSidebar() {
  if (sidebarFrame) {
    cancelAnimationFrame(sidebarFrame);
    sidebarFrame = 0;
  }
  const s = S.snap;
  if (!s) return;
  const sidebar = $('#sidebar');
  const collapsed = !!s.settings.sidebar_collapsed;
  const oldScroll = sidebar.querySelector('.side-scroll');
  const prevScroll = oldScroll ? oldScroll.scrollTop : 0;
  const activeId = s.active_tab;
  const ws = s.workspaces.find((w) => w.id === s.active_workspace) || { name: '工作区' };

  document.body.classList.toggle('collapsed', collapsed);
  document.body.classList.toggle('mac', IS_MAC);
  document.body.classList.toggle('incognito', inIncognito());
  document.documentElement.style.setProperty('--sidebar-w', collapsed ? '0px' : '288px');

  if (collapsed) {
    S.wsMenuOpen = false;
    S.renamingGroup = null;
    S.wsCreating = false;
    sidebar.className = 'sidebar';
    sidebar.innerHTML = '';
    renderToasts();
    return;
  }

  const html = `
      <div class="side-head">
        <div class="brand">
          <span class="brand-mark">${ICONS.logo}</span>
          <span><div class="brand-name">松针</div><div class="brand-sub">Pinea</div></span>
        </div>
        <span class="spacer"></span>
        <button class="icon-btn new-tab-btn" data-action="new-tab" title="新建标签页 (${MOD()}T)">${ICONS.plus}</button>
        <button class="icon-btn collapse-btn" data-action="collapse-sidebar" title="收起侧栏 (${MOD()}B)">${ICONS.sidebar}</button>
      </div>
      <div class="ws-switch">
        <button class="ws-pill ${inIncognito() ? 'incognito' : ''}" data-action="toggle-ws-menu">
          ${inIncognito() ? `<span class="ws-eye">${ICONS.eyeOff}</span>` : '<span class="ws-dot"></span>'}
          <span class="ws-name">${esc(ws.name)}${inIncognito() ? '<span class="ws-sub">Private</span>' : ''}</span>
          <span class="ws-count">${allNodes().filter((n) => n.state !== 'archived').length}</span>
          <span class="chev">${ICONS.chevD}</span>
        </button>
        ${S.wsMenuOpen ? wsMenuHtml(s) : ''}
      </div>
      ${inIncognito() ? `<div class="incognito-note">${ICONS.eyeOff}<span>无痕会话进行中：不记历史、不留登录态，关闭后销毁。网站与网络仍可见。</span></div>
      <button class="close-incognito-btn" data-action="close-incognito">${ICONS.x}关闭无痕工作区</button>` : ''}
      <div class="side-scroll">
        ${s.pinned.length ? `<div class="side-label">固定 <span class="count">${s.pinned.length}</span></div>
          <div class="pinned-grid">${s.pinned.map((n) => pinTileHtml(n, activeId)).join('')}</div>` : ''}
        ${s.groups.map((g) => groupHtml(g, activeId)).join('')}
        ${inIncognito() ? '' : `<button class="new-group-btn" data-action="new-group">${ICONS.plus}新建分组</button>
        ${recentClosedHtml()}`}
      </div>
      ${defaultPromptCardHtml()}
      <div class="toasts" id="toasts"></div>
      ${budgetChipHtml(s)}`;
  sidebar.className = 'sidebar';
  sidebar.innerHTML = html;
  const sc = sidebar.querySelector('.side-scroll');
  if (sc) sc.scrollTop = prevScroll;
  renderToasts();
  if (S.renamingGroup) {
    const inp = sidebar.querySelector('[data-rename-group]');
    if (inp) {
      inp.focus();
      inp.select();
    }
  }
  if (S.wsCreating) {
    const inp = sidebar.querySelector('[data-new-ws]');
    if (inp) inp.focus();
  }
}

function updateBudgetUI() {
  const s = S.snap;
  if (!s) return;
  const old = $('.budget-chip');
  if (old) old.outerHTML = budgetChipHtml(s);
  const pill = $('#mem-pill');
  if (pill) {
    const t = pill.querySelector('.mem-text');
    if (t) t.textContent = `${Math.round(s.budget.total_mb)} MB`;
    pill.classList.toggle('warn', s.budget.loaded > s.budget.cap || overMemoryBudget(s.budget));
  }
  if (S.overlay === 'budget') renderBudget(false);
}

/* ------------------------------------------------------------------ */
/* Topbar                                                              */
/* ------------------------------------------------------------------ */
function initTopbar() {
  const tb = $('#topbar');
  tb.innerHTML = `
    <div class="side-tools" id="side-tools">
      <button class="icon-btn" data-action="expand-sidebar" title="展开侧栏 (${MOD()}B)">${ICONS.sidebar}</button>
      <button class="tab-capsule" id="tab-capsule" data-action="open-tabs" title="切换标签页">
        <span class="cap-fav" id="cap-fav"></span>
        <span class="cap-title" id="cap-title"></span>
        <span class="cap-count" id="cap-count"></span>
        <span class="cap-chev">${ICONS.chevD}</span>
      </button>
      <button class="icon-btn top-newtab" data-action="new-tab" title="新建标签页 (${MOD()}T)">${ICONS.plus}</button>
    </div>
    <div class="nav-btns">
      <button class="nav-btn" id="btn-back" title="后退 (${MOD()}${ALT()}←)">${ICONS.back}</button>
      <button class="nav-btn" id="btn-fwd" title="前进 (${MOD()}${ALT()}→)">${ICONS.fwd}</button>
      <button class="nav-btn" id="btn-reload" title="刷新 (${MOD()}R)">${ICONS.reload}</button>
    </div>
    <div class="omnibox" id="omnibox">
      <span class="omni-lead" id="omni-lead">${ICONS.globe}</span>
      <input id="addr" type="text" spellcheck="false" autocomplete="off" autocapitalize="off" placeholder="搜索或输入网址" />
      <div class="omni-right" id="omni-right"></div>
    </div>
    <div class="top-actions" id="top-actions">
      <button class="icon-btn" data-action="open-find" title="页内查找 (${MOD()}F)">${ICONS.find}</button>
      <button class="icon-btn" data-action="open-downloads" title="下载内容 (${MOD()}J)">${ICONS.download}</button>
      <button class="mem-pill" id="mem-pill" data-action="open-budget" title="资源与预算 (${MOD()}⇧M)"><span class="pip"></span><span class="mem-text">— MB</span></button>
      <button class="icon-btn" id="btn-ai-panel" data-action="open-ai-panel" title="AI 对话 (${MOD()}⇧A)">${ICONS.chat}</button>
      <button class="icon-btn" id="btn-ai" data-action="open-ai" title="AI 助手">${ICONS.ai}</button>
      <button class="icon-btn" id="btn-settings" data-action="open-settings" title="设置">${ICONS.gear}<span class="update-dot" id="update-dot" hidden></span></button>
    </div>
    ${IS_MAC ? '' : `<div class="win-ctrls" id="win-ctrls">
      <button class="win-btn" data-win="minimize" title="最小化">${ICONS.winMin}</button>
      <button class="win-btn" data-win="toggle_maximize" title="最大化 / 还原">${ICONS.winMax}</button>
      <button class="win-btn close" data-win="close" title="关闭">${ICONS.x}</button>
    </div>`}
    <div class="findbar" id="findbar">
      ${ICONS.find}
      <input id="find-input" type="text" placeholder="在页面中查找" spellcheck="false" autocomplete="off" />
      <span class="find-count" id="find-count"></span>
      <button class="find-btn" id="find-prev" title="上一个 (⇧↵)">${ICONS.chevU}</button>
      <button class="find-btn" id="find-next" title="下一个 (↵)">${ICONS.chevD}</button>
      <button class="find-btn" id="find-close" title="关闭 (esc)">${ICONS.x}</button>
    </div>
    <div class="top-toast" id="top-toast"></div>
    <div class="progress" id="progress"></div>`;

  const addr = $('#addr');
  addr.addEventListener('focus', () => {
    // Do NOT select() here. The focus event fires during the opening mouse click,
    // which also hides the tab webview; a programmatic selection at that moment
    // makes WebKit keep the whole URL selected and swallow the caret on every
    // later click, so individual characters can never be edited with the mouse.
    openOmni();
  });
  addr.addEventListener('input', () => {
    S.omniQuery = addr.value;
    S.omniSel = 0;
    syncOmniDraft();
    scheduleOmni();
  });
  addr.addEventListener('keydown', onOmniKey);
  addr.addEventListener('blur', () => {
    setTimeout(() => {
      if (S.overlay === 'omnibox' && document.activeElement !== addr) closeOverlay();
    }, 0);
  });
  $('#omnibox').addEventListener('mousedown', (e) => {
    if (e.target === addr) {
      // Only the click that opens the address bar selects the whole URL (so
      // typing replaces it). Once the bar is active, leave the click to WebKit
      // so it places the caret or drag-selects text for editing.
      if (S.overlay !== 'omnibox') {
        e.preventDefault();
        addr.focus();
        addr.select();
      }
      return;
    }
    if (!e.target.closest('button')) {
      e.preventDefault();
      if (S.overlay !== 'omnibox') {
        addr.focus();
        addr.select();
      } else {
        addr.focus();
      }
    }
  });

  $('#btn-back').addEventListener('click', () => {
    const a = activeNode();
    if (a) runCmd('go_back', { id: a.id });
  });
  $('#btn-fwd').addEventListener('click', () => {
    const a = activeNode();
    if (a) runCmd('go_forward', { id: a.id });
  });
  $('#btn-reload').addEventListener('click', () => {
    const a = activeNode();
    if (a) runCmd('reload', { id: a.id });
  });

  const fi = $('#find-input');
  let findTimer = null;
  fi.addEventListener('input', () => {
    S.find.query = fi.value;
    clearTimeout(findTimer);
    if (!S.find.query) {
      S.find.count = 0;
      S.find.index = -1;
      updateFindUI();
      const a = activeNode();
      if (a) invoke('clear_find', { id: a.id }).catch(() => {});
      return;
    }
    findTimer = setTimeout(() => runFind(true), 110);
  });
  fi.addEventListener('keydown', (e) => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === 'Enter') {
      e.preventDefault();
      runFind(!e.shiftKey);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      closeFind();
    }
  });
  $('#find-prev').addEventListener('click', () => runFind(false));
  $('#find-next').addEventListener('click', () => runFind(true));
  $('#find-close').addEventListener('click', () => closeFind());
}

/* ------------------------------------------------------------------ */
/* Window chrome: drag handle + custom buttons                          */
/* ------------------------------------------------------------------ */
// On Windows/Linux the native title bar is hidden, so the shell's own bars
// double as the drag handle and the topbar carries min / max / close buttons.
// macOS keeps its title bar and traffic lights, but the content is drawn under
// it, so dragging from the same bars goes through the same command.
function initWindowChrome() {
  const isInteractive = (t) =>
    !!(t && t.closest && t.closest('button, input, textarea, select, a, .omnibox'));

  const onBarMouseDown = (e) => {
    if (e.button !== 0 || isInteractive(e.target)) return;
    // Second press of a double-click toggles maximize, like a native caption.
    invoke('window_ctl', { action: e.detail === 2 ? 'toggle_maximize' : 'drag' }).catch(() => {});
  };

  $('#topbar').addEventListener('mousedown', onBarMouseDown);
  $('#sidebar').addEventListener('mousedown', (e) => {
    if (e.target.closest && e.target.closest('.side-head')) onBarMouseDown(e);
  });
  const ctrls = $('#win-ctrls');
  if (ctrls) {
    ctrls.addEventListener('click', (e) => {
      const b = e.target.closest('[data-win]');
      if (b) invoke('window_ctl', { action: b.dataset.win }).catch(() => {});
    });
  }
}

/** 地址栏文本：导航提交前用刚输入的地址，提交后回到 tab 的真实地址。 */
function addressText(active) {
  const p = S.addrPending;
  if (!p) return active ? active.url : '';
  if (!active || p.tabId !== active.id) {
    S.addrPending = null;
    return active ? active.url : '';
  }
  // 主框架一提交（地址离开起点，重定向也算）就交回真实地址。
  if (active.url !== p.from) {
    S.addrPending = null;
    return active.url;
  }
  if (active.loading) return p.url;
  // 还没开始加载：先顶住输入的内容；5 秒仍无动静说明这次导航失败了。
  if (Date.now() - p.at > 5000) {
    S.addrPending = null;
    return active.url;
  }
  return p.url;
}

function updateTopbar() {
  const s = S.snap;
  if (!s) return;
  const b = s.budget;
  const active = activeNode();
  const addr = $('#addr');
  if (document.activeElement !== addr && S.overlay !== 'omnibox') {
    addr.value = addressText(active);
  }
  addr.placeholder = active ? '搜索或输入网址' : '搜索或输入网址，回车打开';
  const lead = $('#omni-lead');
  if (active) {
    const secure = active.url.startsWith('https://');
    lead.className = 'omni-lead' + (secure ? ' secure' : '');
    lead.innerHTML = secure ? ICONS.lock : ICONS.globe;
  } else {
    lead.className = 'omni-lead';
    lead.innerHTML = ICONS.search;
  }
  const back = $('#btn-back');
  const fwd = $('#btn-fwd');
  const reload = $('#btn-reload');
  back.disabled = !active || !active.can_back;
  fwd.disabled = !active || !active.can_forward;
  reload.classList.toggle('spin', !!(active && active.loading));
  reload.disabled = !active;
  $('#progress').classList.toggle('on', !!(active && active.loading));

  let right = '';
  if (inIncognito()) {
    right += `<span class="incognito-badge" title="无痕工作区：关闭后不留本机记录">${ICONS.eyeOff}无痕</span>`;
  }
  if (active) {
    right += active.retained
      ? `<button class="omni-btn on" data-action="toggle-retain" title="已收藏（${MOD()}D）：关闭后归档保留">${ICONS.starFill}</button>`
      : `<button class="omni-btn" data-action="toggle-retain" title="${active.incognito ? `收藏到普通工作区（${MOD()}D，显式保存会持久保留）` : `收藏标签（${MOD()}D，关闭后归档）`}">${ICONS.star}</button>`;
    if (Math.abs((active.zoom || 1) - 1) > 0.001) {
      right += `<button class="zoom-pill" data-action="zoom-reset" title="恢复 100%">${Math.round(active.zoom * 100)}%</button>`;
    }
  }
  right += `<span class="omni-kbd"><kbd>${MOD()} K</kbd></span>`;
  const or = $('#omni-right');
  if (or.dataset.sig !== right) {
    or.innerHTML = right;
    or.dataset.sig = right;
  }
  const pill = $('#mem-pill');
  const mt = pill.querySelector('.mem-text');
  if (mt) mt.textContent = `${Math.round(b.total_mb)} MB`;
  pill.classList.toggle('warn', b.loaded > b.cap || overMemoryBudget(b));
  $('#topbar').classList.toggle('finding', S.find.open);

  const cap = $('#tab-capsule');
  if (cap) {
    const fav = $('#cap-fav');
    const sig = active ? `${active.id}|${active.favicon || ''}` : '';
    if (fav && fav.dataset.sig !== sig) {
      fav.dataset.sig = sig;
      fav.innerHTML = active ? favWrap(active) : `<span class="fav-wrap">${ICONS.globe}</span>`;
    }
    const title = $('#cap-title');
    const activeTitle = active ? active.title || active.domain || active.url : '新标签页';
    if (title) title.textContent = activeTitle;
    const count = s.pinned.length + allNodes().filter((n) => n.state !== 'archived').length;
    const cnt = $('#cap-count');
    if (cnt) cnt.textContent = String(count);
    cap.title = active ? `${activeTitle} · ${count} 个标签` : `切换标签页 · ${count} 个标签`;
  }
}

/* ------------------------------------------------------------------ */
/* Start page                                                          */
/* ------------------------------------------------------------------ */
function branchArt() {
  return `<svg class="sp-art" viewBox="0 0 420 420" fill="none" aria-hidden="true">
    <path class="branch" d="M360 410C320 340 296 280 250 200C228 160 204 122 170 66" stroke-width="2.4" stroke-linecap="round" opacity=".45"/>
    <path class="branch" d="M292 300C258 286 226 288 196 308" stroke-width="2" stroke-linecap="round" opacity=".35"/>
    <path class="branch" d="M232 172C202 164 172 168 146 186" stroke-width="2" stroke-linecap="round" opacity=".35"/>
    <path class="branch" d="M188 92C212 78 240 74 268 82" stroke-width="2" stroke-linecap="round" opacity=".35"/>
    <ellipse class="leaf" cx="250" cy="200" rx="34" ry="13" transform="rotate(-38 250 200)" opacity=".16"/>
    <ellipse class="leaf" cx="204" cy="126" rx="30" ry="11" transform="rotate(24 204 126)" opacity=".13"/>
    <ellipse class="leaf" cx="300" cy="262" rx="30" ry="11" transform="rotate(-22 300 262)" opacity=".14"/>
    <ellipse class="leaf" cx="170" cy="182" rx="26" ry="10" transform="rotate(-34 170 182)" opacity=".12"/>
    <ellipse class="leaf" cx="150" cy="64" rx="24" ry="9" transform="rotate(30 150 64)" opacity=".13"/>
    <ellipse class="leaf amber" cx="292" cy="118" rx="22" ry="8.5" transform="rotate(-14 292 118)" opacity=".14"/>
    <ellipse class="leaf amber" cx="118" cy="242" rx="24" ry="9" transform="rotate(18 118 242)" opacity=".12"/>
    <circle class="dot amber" cx="334" cy="168" r="4" opacity=".3"/>
    <circle class="dot" cx="128" cy="140" r="3" opacity=".3"/>
  </svg>`;
}

/* 冷存标签点击恢复时的骨架屏。Rust 侧在首个文档就绪前不显示页面 webview
   （见 browser::reveal_tab），这段时间内容区用骨架屏占位，避免先闪白屏。
   loading 为 true 恰好等于「点了但页面还没画出来」。 */
function renderStageSkeleton() {
  const el = $('#stage-skeleton');
  if (!el) return;
  const a = activeNode();
  el.hidden = !(a && a.loading);
}

function renderStartPage() {
  const sp = $('#startpage');
  const s = S.snap;
  if (!s) return;
  if (s.active_tab) {
    sp.classList.add('hidden');
    sp.innerHTML = '';
    return;
  }
  sp.classList.remove('hidden');
  const now = new Date();
  const h = now.getHours();
  const greet = h < 5 ? '夜深了' : h < 9 ? '早上好' : h < 12 ? '上午好' : h < 14 ? '中午好' : h < 18 ? '下午好' : '晚上好';
  const days = ['星期日', '星期一', '星期二', '星期三', '星期四', '星期五', '星期六'];
  const dateStr = `${now.getFullYear()} 年 ${now.getMonth() + 1} 月 ${now.getDate()} 日 · ${days[now.getDay()]}`;
  const nodes = allNodes()
    .filter((n) => n.state !== 'archived')
    .sort((a, b) => b.accessed_at - a.accessed_at);
  const recent = nodes.slice(0, 5);
  const ws = s.workspaces.find((w) => w.id === s.active_workspace);

  const recentHtml = recent.length
    ? recent
        .map(
          (n) => `<button class="sp-row" data-action="activate" data-id="${n.id}">
            ${favWrap(n)}
            <span class="t">${esc(n.title || n.domain || n.url)}</span>
            <span class="badge ${n.state}">${STATE_LABEL[n.state] || n.state}</span>
          </button>`
        )
        .join('')
    : inIncognito()
      ? `<div class="sp-empty">还没有无痕标签。在上方输入网址或搜索开始；关闭无痕工作区后，浏览记录与登录态都会销毁。</div>`
      : `<div class="sp-empty">还没有标签。在上方输入网址或搜索，新标签会落进「${esc(ws ? ws.name : '')} / 默认分组」。</div>`;

  const shortcuts = [
    [`新建标签页`, `${MOD()} T`],
    [`无痕工作区`, `${MOD()} ⇧ N`],
    [`收藏当前标签`, `${MOD()} D`],
    [`快速查找`, `${MOD()} K`],
    [`聚焦地址栏`, `${MOD()} L`],
    [`页内查找`, `${MOD()} F`],
    [`强制刷新`, `⇧${MOD()} R`],
    [`资源与预算`, `${MOD()} ⇧ M`],
    [`折叠侧栏`, `${MOD()} B`],
    [`后退 / 前进`, `${MOD()} [ / ]`],
    [`切换标签页`, `Ctrl ⇥`],
    [`指定标签页`, `${MOD()} 1–9`],
    [`恢复标签页`, `${MOD()} ⇧ T`],
    [`历史记录`, HIST_KEY()],
    [`缩放`, `${MOD()} + − 0`],
    [`全屏`, `⇧${MOD()} F`],
    [`打印`, `${MOD()} P`],
    [`开发者工具`, `${ALT()} ${MOD()} I`],
  ]
    .map(([label, k]) => `<div class="sp-shortcut"><span>${label}</span><kbd>${k}</kbd></div>`)
    .join('');

  sp.innerHTML = `
    <div class="sp-scroll">
    <div class="sp-inner">
      <div class="sp-date">${dateStr}</div>
      ${inIncognito()
        ? `<h1 class="sp-greet">无痕工作区<span class="accent">。</span></h1>
      <p class="sp-sub">这里的浏览不记历史、不留登录态，关闭工作区后全部销毁。但它不隐藏你的 IP：网站、网络运营方仍能看到访问，登录账号后网站也知道你是谁。下载的文件会保留在磁盘上。</p>`
        : `<h1 class="sp-greet">${greet}<span class="accent">。</span></h1>
      <p class="sp-sub">收放有度，针针有数。输入网址、搜索，或按 ${MOD()} K 快速查找标签、历史与命令。</p>`}
      <button class="sp-search" data-action="focus-omnibox">
        <span class="ico">${ICONS.search}</span>
        <span class="ph">搜索或输入网址…</span>
        <span class="keys"><kbd>${MOD()}</kbd><kbd>L</kbd></span>
      </button>
      <div class="sp-cards">
        <div class="sp-card">
          <div class="sp-card-title">继续浏览 <span>${recent.length ? '最近访问' : ''}</span></div>
          ${recentHtml}
        </div>
        <div class="sp-card">
          <div class="sp-card-title">快捷键</div>
          <div class="sp-shortcuts">${shortcuts}</div>
        </div>
      </div>
      <div class="sp-tips">
        <span><b>标签 GC</b> 隐藏 3 分钟温存、15 分钟冷存，内存不随标签数无界增长</span>
        <span><b>两级树</b> 工作区 → 分组 → 标签，默认分组、收藏与已归档内置</span>
      </div>
    </div>
    </div>
    ${branchArt()}`;
}

/* ------------------------------------------------------------------ */
/* Commands & items                                                    */
/* ------------------------------------------------------------------ */
const COMMANDS = [
  { id: 'incognito', title: '打开无痕工作区', sub: '不记历史、不留登录态，关闭后销毁', kbd: () => `${MOD()}⇧N`, icon: 'eyeOff', keywords: 'incognito private wuhen yinsi 无痕 隐私', run: async () => { await closeOverlayThen(() => invoke('open_incognito', {})); } },
  { id: 'close-incognito', title: '关闭无痕工作区', sub: '销毁无痕会话的全部标签与登录态', icon: 'eyeOff', keywords: 'incognito close wuhen guanbi 无痕 关闭', run: async () => { await closeOverlay(); confirmCloseIncognito(); } },
  { id: 'new-tab', title: '新建标签页', sub: '回到起始页，开始新的浏览', kbd: () => `${MOD()}T`, icon: 'plus', keywords: 'new tab xinjian xinbiaoqian', run: async () => { await closeOverlayThen(() => invoke('new_tab')); } },
  { id: 'ai', title: 'AI 助手', sub: '配置模型、API Key 与查看用量', icon: 'ai', keywords: 'ai llm openai key api moxing 模型 密钥 配置', run: async () => { await openOverlay('ai'); } },
  { id: 'budget', title: '资源与预算', sub: '查看内存、已加载标签与回收策略', kbd: () => `${MOD()}⇧M`, icon: 'gauge', keywords: 'budget memory yusuan neicun ziyuan', run: async () => { await openOverlay('budget'); } },
  { id: 'settings', title: '设置', sub: '字号、搜索引擎、同步与默认浏览器', icon: 'gear', keywords: 'settings shezhi zihao ziti font search engine sousuo lishi moren liulanqi', run: async () => { await openOverlay('settings'); } },
  { id: 'downloads', title: '下载内容', sub: '查看最近下载的文件', kbd: () => `${MOD()}J`, icon: 'download', keywords: 'download xiazai', run: async () => { await openOverlay('downloads'); } },
  { id: 'history', title: '历史记录', sub: '按天浏览访问历史，可搜索、删除', kbd: () => HIST_KEY(), icon: 'clock', keywords: 'history lishi lishijilu fangwen jilu', run: async () => { await openHistory(); } },
  { id: 'find', title: '页内查找', sub: '在当前页面中查找文字', kbd: () => `${MOD()}F`, icon: 'find', keywords: 'find chazhao', run: async () => { await closeOverlay(); openFind(); } },
  { id: 'devtools', title: '开发者工具', sub: '检查元素、查看控制台与网络请求', kbd: () => `${ALT()} ${MOD()} I`, icon: 'code', keywords: 'devtools inspect console jiancha kongzhitai shencha yuansu', run: async () => { await closeOverlay(); invoke('toggle_devtools').catch(() => {}); } },
  { id: 'console', title: '开发者控制台', sub: '打开 Console 面板查看日志与报错', kbd: () => `${ALT()} ${MOD()} J`, icon: 'code', keywords: 'console devtools kongzhitai rizhi', run: async () => { await closeOverlay(); invoke('open_console').catch(() => {}); } },
  { id: 'sidebar', title: '收起 / 展开侧栏', sub: '收起后网页满宽，标签收进顶栏', kbd: () => `${MOD()}B`, icon: 'sidebar', keywords: 'sidebar celan shouqi', run: async () => { await closeOverlay(); toggleSidebar(); } },
  { id: 'tabs', title: '切换标签页', sub: '从列表选择要切换的标签', icon: 'doc', keywords: 'tabs qiehuan biaoqianye', run: async () => { await closeOverlay(); openOverlay('tabs'); } },
  { id: 'pin', title: '固定 / 取消固定当前标签', sub: '固定标签永不自动回收', icon: 'pin', keywords: 'pin guding', run: async () => { const a = activeNode(); await closeOverlay(); if (a) runCmd('toggle_pin', { id: a.id }); } },
  { id: 'retain', title: '收藏 / 取消收藏当前标签', sub: '收藏的标签关闭后归档保留，不会丢失', icon: 'star', keywords: 'bookmark shoucang baoliu 收藏', run: async () => { const a = activeNode(); await closeOverlay(); if (a) runCmd('toggle_retained', { id: a.id }); } },
  { id: 'reload', title: '刷新当前页面', sub: '重新加载当前标签页', kbd: () => `${MOD()}R`, icon: 'reload', keywords: 'reload shuaxin', run: async () => { const a = activeNode(); await closeOverlay(); if (a) runCmd('reload', { id: a.id }); } },
  { id: 'reload-hard', title: '强制刷新当前页面', sub: '忽略缓存，向服务器重新校验', kbd: () => `⇧${MOD()}R`, icon: 'reload', keywords: 'hard reload qiangzhi shuaxin', run: async () => { const a = activeNode(); await closeOverlay(); if (a) runCmd('reload_hard', { id: a.id }); } },
];

async function runCmd(cmd, args) {
  try {
    const res = await invoke(cmd, args || {});
    if (res && res.groups) setSnapshot(res);
    return res;
  } catch (e) {
    toast('error', '操作失败', String(e && e.message ? e.message : e));
    return null;
  }
}

async function activateTab(id, archived = false) {
  const n = findNode(id);
  // 这一轮预加载已经完成使命（页面已打开）。清掉去重记录，等它以后被 GC
  // 重新冷存后，再悬停还能预加载一次。
  preloadedTabs.delete(id);
  const coldOpen = archived || (n && n.state === 'archived');
  if (S.overlay) {
    await closeOverlayThen(() => (coldOpen ? invoke('open_archived', { id }) : invoke('activate_tab', { id })));
    return;
  }
  const res = coldOpen ? await invoke('open_archived', { id }) : await invoke('activate_tab', { id });
  setSnapshot(res);
}

async function closeTab(id) {
  const snap = await runCmd('close_tab', { id });
  return snap;
}

/** 删除收藏组里的书签目录：连带其中的书签，只影响松针，不回写 Chrome。 */
function confirmFolderDelete(id) {
  const n = findNode(id);
  if (!n) return;
  confirmAction(
    '删除书签目录',
    `「${n.title}」及其中的书签将从收藏组删除，不会影响 Chrome 中的书签。`,
    '删除',
    true,
    () => runCmd('delete_node', { id })
  );
}

async function toggleSidebar() {
  if (!S.snap) return;
  await runCmd('set_sidebar', { collapsed: !S.snap.settings.sidebar_collapsed });
}

async function newTabFromShell() {
  // A new tab means "back to the start page". Do not auto-focus the address
  // bar: that opens the omnibox overlay and hides the start page the user
  // expects to see. The Rust side already returns focus to the shell webview.
  if (S.overlay) {
    await closeOverlayThen(() => invoke('new_tab'));
    return;
  }
  await runCmd('new_tab');
}

/** Zoom the active tab, or the shell/start page when no tab is open. */
async function applyZoom(delta) {
  const a = activeNode();
  if (a) {
    await runCmd('zoom_step', { id: a.id, delta });
    return;
  }
  try {
    await invoke('zoom_shell', { delta });
  } catch (e) {
    toast('error', '缩放失败', String(e && e.message ? e.message : e));
  }
}

function tabPickerSections(s) {
  const sections = [];
  if (s.pinned.length) sections.push({ label: '固定', nodes: s.pinned });
  for (const g of s.groups) {
    if (g.kind === 'archive') continue;
    const nodes = g.nodes.filter((n) => n.state !== 'archived');
    if (nodes.length) sections.push({ label: g.name, nodes });
  }
  return sections;
}

function switchableTabs() {
  if (!S.snap) return [];
  return tabPickerSections(S.snap).flatMap((sec) => sec.nodes);
}

function cycleTab(dir) {
  const list = switchableTabs();
  if (!list.length) return;
  let idx = list.findIndex((n) => n.id === S.snap.active_tab);
  if (idx < 0) idx = dir > 0 ? -1 : 0;
  const next = list[(idx + dir + list.length) % list.length];
  if (next) activateTab(next.id);
}

async function openForceNew(url) {
  if (S.overlay) await closeOverlayThen(() => invoke('open_url', { url, opts: { forceNew: true } }));
  else setSnapshot(await invoke('open_url', { url, opts: { forceNew: true } }));
}

async function openInIncognito(url) {
  const opts = { forceNew: true, incognito: true };
  if (S.overlay) await closeOverlayThen(() => invoke('open_url', { url, opts }));
  else setSnapshot(await invoke('open_url', { url, opts }));
}

async function openInNormal(url) {
  const opts = { forceNew: true, forceNormal: true };
  if (S.overlay) await closeOverlayThen(() => invoke('open_url', { url, opts }));
  else setSnapshot(await invoke('open_url', { url, opts }));
  toast('info', '已在普通工作区打开', '此后该标签会正常记录历史。');
}

function tabItem(n, q) {
  return {
    type: 'tab',
    id: n.id,
    title: n.title || n.domain || n.url,
    url: n.url,
    domain: n.domain,
    state: n.state,
    sub: n.path ? `${n.path} · ${n.url}` : n.url,
    group: q ? '标签' : '最近标签',
    incognito: !!n.incognito,
  };
}

function looksLikeUrl(q) {
  return !/\s/.test(q) && /^(https?:\/\/|localhost(:\d+)?(\/|$)|[\w-]+(\.[\w-]+)+(\/.*)?$)/i.test(q);
}

function goItem(query) {
  const s = S.snap;
  const engine = (s && s.settings.search_engine) || 'bing';
  const looksUrl = looksLikeUrl(query);
  return {
    type: 'go',
    looksUrl,
    title: looksUrl ? `打开 ${query}` : `搜索 “${query}”`,
    sub: looksUrl ? '在地址栏中打开' : `使用 ${ENGINE_LABEL[engine] || '必应'} 搜索`,
    value: query,
    group: '建议',
  };
}

async function buildItems(q) {
  const s = S.snap;
  const items = [];
  if (!s) return items;
  const query = (q || '').trim();
  const lower = query.toLowerCase();
  const engine = s.settings.search_engine || 'bing';

  if (query) {
    items.push(goItem(query));
  }

  // local tabs from snapshot
  const seen = new Set();
  const local = [];
  for (const n of [...allNodes(), ...s.pinned]) {
    if (seen.has(n.id)) continue;
    seen.add(n.id);
    if (!query || (n.title || '').toLowerCase().includes(lower) || (n.url || '').toLowerCase().includes(lower)) {
      local.push(n);
    }
  }
  local.sort((a, b) => b.accessed_at - a.accessed_at);
  const localPick = (query ? local : local.filter((n) => n.state !== 'archived')).slice(0, query ? 5 : 6);
  for (const n of localPick) items.push(tabItem(n, query));

  // backend search (all workspaces + history); never inside incognito, so
  // normal history and tabs do not surface as suggestions there.
  if (query && !inIncognito()) {
    try {
      const res = await invoke('search', { query });
      const have = new Set(items.filter((i) => i.type === 'tab').map((i) => i.id));
      for (const t of res.tabs || []) {
        if (have.has(t.id)) continue;
        have.add(t.id);
        items.push({
          type: 'tab',
          id: t.id,
          title: t.title,
          url: t.url,
          domain: t.domain,
          state: t.state,
          sub: `${t.path} · ${t.url}`,
          group: '标签',
        });
      }
      for (const h of res.history || []) {
        items.push({
          type: 'history',
          title: h.title || h.url,
          url: h.url,
          domain: hostOf(h.url),
          sub: h.url,
          group: '历史',
        });
      }
    } catch (e) {}
  }

  for (const c of COMMANDS) {
    if (inIncognito() && (c.id === 'history' || c.id === 'pin' || c.id === 'incognito')) continue;
    if (!inIncognito() && c.id === 'close-incognito' && !(S.snap && S.snap.incognito_active)) continue;
    if (!query || c.title.toLowerCase().includes(lower) || (c.keywords || '').includes(lower)) {
      const incognitoRetain = inIncognito() && c.id === 'retain';
      items.push({
        type: 'command',
        id: c.id,
        title: incognitoRetain ? '收藏到普通工作区（显式保存）' : c.title,
        sub: incognitoRetain ? '会持久保留到普通工作区；无痕会话本身仍不留记录' : c.sub,
        kbd: c.kbd ? c.kbd() : '',
        icon: c.icon,
        group: '命令',
        run: c.run,
      });
    }
  }
  return items.slice(0, 30);
}

function itemHtml(it, idx, selected) {
  let ico = '';
  if (it.type === 'go') {
    ico = `<span class="li-ico ${it.looksUrl ? 'go' : 'search'}">${it.looksUrl ? ICONS.globe : ICONS.search}</span>`;
  } else if (it.type === 'tab') {
    ico = `<span class="li-ico">${favWrap({ domain: it.domain, url: it.url, incognito: it.incognito })}</span>`;
  } else if (it.type === 'history') {
    ico = `<span class="li-ico">${ICONS.clock}</span>`;
  } else {
    ico = `<span class="li-ico">${ICONS[it.icon] || ICONS.ai}</span>`;
  }
  const meta =
    it.type === 'tab'
      ? `<span class="badge-state ${it.state}">${STATE_LABEL[it.state] || it.state}</span>`
      : it.type === 'go'
      ? `<span class="li-kbd">↵</span>`
      : it.kbd
      ? `<span class="li-kbd">${esc(it.kbd)}</span>`
      : '';
  const q = S.omniQuery.trim();
  return `<div class="list-item ${selected ? 'sel' : ''}" data-item-idx="${idx}">
    ${ico}
    <div class="li-main">
      <div class="li-title">${it.type === 'go' ? esc(it.title) : hl(it.title, q)}</div>
      ${it.sub ? `<div class="li-sub">${esc(it.sub)}</div>` : ''}
    </div>
    <div class="li-meta">${meta}</div>
  </div>`;
}

function listHtml(items, sel) {
  if (!items.length) return `<div class="pal-empty">没有匹配的标签、历史或命令</div>`;
  let out = '';
  let lastGroup = '';
  items.forEach((it, idx) => {
    if (it.group && it.group !== lastGroup) {
      out += `<div class="list-label">${esc(it.group)}</div>`;
      lastGroup = it.group;
    }
    out += itemHtml(it, idx, idx === sel);
  });
  return out;
}

/** 记住地址栏刚提交的地址，加载期间别被旧地址覆盖。 */
function rememberPendingAddr(text) {
  const url = String(text || '').trim();
  const a = activeNode();
  S.addrPending = url && a ? { tabId: a.id, from: a.url, url, at: Date.now() } : null;
}

async function executeItem(it) {
  if (!it) return;
  if (it.type === 'go') {
    rememberPendingAddr(it.value);
    await closeOverlayThen(() => invoke('navigate', { input: it.value }));
  } else if (it.type === 'tab') {
    await closeOverlayThen(() => (it.state === 'archived' ? invoke('open_archived', { id: it.id }) : invoke('activate_tab', { id: it.id })));
  } else if (it.type === 'history') {
    rememberPendingAddr(it.url);
    await closeOverlayThen(() => invoke('navigate', { input: it.url }));
  } else if (it.type === 'command') {
    // 从地址栏快速查找执行命令时先收起地址栏：命令自己会打开目标浮层
    // （设置 / 预算 / AI…），若地址栏仍保持焦点，输入会被地址栏吃掉。
    if (S.overlay === 'omnibox') await closeOverlay();
    await it.run();
  }
}

/* ------------------------------------------------------------------ */
/* Overlays                                                            */
/* ------------------------------------------------------------------ */
const overlayRoot = $('#overlay-root');
let overlayChain = Promise.resolve();
function setNativeOverlay(open) {
  overlayChain = overlayChain.then(() => invoke('set_overlay', { open }).catch(() => {}));
  return overlayChain;
}

async function openOverlay(kind) {
  const wasOpen = !!S.overlay;
  if (kind === 'settings' && S.overlay !== 'settings') {
    // 每次打开设置页都从后端已保存配置重新回显，清掉上次未保存草稿与提示。
    S.sync.draft = null;
    S.sync.msg = '';
  }
  S.overlay = kind;
  if (!wasOpen) {
    await setNativeOverlay(true);
  }
  renderOverlay();
}

async function closeOverlay() {
  if (!S.overlay) return;
  const was = S.overlay;
  const wasOmni = S.overlay === 'omnibox';
  S.overlay = null;
  S.confirmData = null;
  if (was === 'vault') resetVaultUi();
  if (was === 'settings') syncPollStop();
  const ob = $('#omnibox');
  if (ob) ob.classList.remove('focus');
  overlayRoot.innerHTML = '';
  renderToasts();
  if (wasOmni) {
    const addr = $('#addr');
    if (document.activeElement === addr) addr.blur();
  }
  await setNativeOverlay(false);
  if (S.find.open) $('#find-input')?.focus();
}

/** Close the current overlay, run an action that may switch the active webview,
 *  then reveal whatever tab is active afterwards. Avoids flashing the old page. */
async function closeOverlayThen(fn) {
  const was = S.overlay;
  S.overlay = null;
  S.confirmData = null;
  if (was === 'vault') resetVaultUi();
  if (was === 'settings') syncPollStop();
  const ob = $('#omnibox');
  if (ob) ob.classList.remove('focus');
  overlayRoot.innerHTML = '';
  renderToasts();
  const addr = $('#addr');
  if (addr && document.activeElement === addr) addr.blur();
  let res;
  try {
    res = await fn();
    if (res && res.groups) setSnapshot(res);
  } catch (e) {
    toast('error', '操作失败', String(e && e.message ? e.message : e));
  }
  await setNativeOverlay(false);
  if (S.find.open) $('#find-input')?.focus();
  return res;
}

function renderOverlay() {
  if (!S.overlay) {
    overlayRoot.innerHTML = '';
    renderToasts();
    return;
  }
  if (S.overlay === 'omnibox') renderOmniPanel();
  else if (S.overlay === 'budget') renderBudget(true);
  else if (S.overlay === 'settings') renderSettings();
  else if (S.overlay === 'ai') renderAiConfig();
  else if (S.overlay === 'downloads') renderDownloads();
  else if (S.overlay === 'history') renderHistory();
  else if (S.overlay === 'confirm') renderConfirm();
  else if (S.overlay === 'tabs') renderTabsPanel();
  else if (S.overlay === 'permission') renderPermission();
  else if (S.overlay === 'vault') renderVault();
  renderToasts();
}

/* --- omnibox --- */
let omniTimer = null;
let omniSeq = 0;

function scheduleOmni() {
  clearTimeout(omniTimer);
  omniTimer = setTimeout(refreshOmni, 70);
}

/** Reflect the typed text in the suggestion list right away. The full list is
 *  rebuilt asynchronously (debounce + backend search), so without this an Enter
 *  pressed soon after typing would execute a sticky suggestion from the previous
 *  query (e.g. the tab's old URL) instead of what the user just typed. */
function syncOmniDraft() {
  const q = S.omniQuery.trim();
  if (!q) {
    // Leave the previous list on screen until refreshOmni replaces it, but mark it
    // stale so Enter cannot fire it.
    S.omniItemsFor = null;
    return;
  }
  S.omniItems = [goItem(q)];
  S.omniItemsFor = q;
  if (S.overlay === 'omnibox') updateOmniList(false);
}

async function refreshOmni() {
  const seq = ++omniSeq;
  const q = S.omniQuery;
  const items = await buildItems(q);
  if (seq !== omniSeq) return;
  S.omniItems = items;
  S.omniItemsFor = q.trim();
  if (S.omniSel >= items.length) S.omniSel = Math.max(0, items.length - 1);
  if (S.overlay === 'omnibox') updateOmniList();
}

function renderOmniPanel() {
  const addr = $('#addr');
  const rect = addr.getBoundingClientRect();
  if (!overlayRoot.querySelector('.omni-panel')) {
    overlayRoot.innerHTML = `<div class="overlay-backdrop omni" data-close-overlay></div>
      <div class="omni-panel" id="omni-panel" style="left:${Math.round(rect.left)}px; top:${Math.round(rect.bottom + 6)}px; width:${Math.round(rect.width)}px;">
        <div class="list-scroll" id="omni-list"></div>
        <div class="panel-foot">
          <span class="hint"><kbd>↑↓</kbd> 选择</span>
          <span class="hint"><kbd>↵</kbd> 打开</span>
          <span class="hint"><kbd>esc</kbd> 关闭</span>
          <span class="grow"></span>
          <span id="omni-count"></span>
        </div>
      </div>`;
    const panel = $('#omni-panel');
    panel.addEventListener('mousedown', (e) => e.preventDefault());
    panel.addEventListener('click', (e) => {
      const row = e.target.closest('[data-item-idx]');
      if (row) executeItem(S.omniItems[+row.dataset.itemIdx]);
    });
    panel.addEventListener('mousemove', (e) => {
      const row = e.target.closest('[data-item-idx]');
      if (row && +row.dataset.itemIdx !== S.omniSel) {
        S.omniSel = +row.dataset.itemIdx;
        updateOmniList(false);
      }
    });
  } else {
    const panel = $('#omni-panel');
    panel.style.left = `${Math.round(rect.left)}px`;
    panel.style.top = `${Math.round(rect.bottom + 6)}px`;
    panel.style.width = `${Math.round(rect.width)}px`;
  }
  updateOmniList();
}

function updateOmniList(scroll = true) {
  const list = $('#omni-list');
  if (!list) return;
  list.innerHTML = listHtml(S.omniItems, S.omniSel);
  const cnt = $('#omni-count');
  if (cnt) cnt.textContent = S.omniItems.length ? `${S.omniItems.length} 项` : '';
  if (scroll) {
    const sel = list.querySelector('.list-item.sel');
    if (sel) sel.scrollIntoView({ block: 'nearest' });
  }
}

function onOmniKey(e) {
  if (e.isComposing || e.keyCode === 229) return;
  const n = S.omniItems.length;
  if (e.key === 'ArrowDown') {
    e.preventDefault();
    if (n) {
      S.omniSel = (S.omniSel + 1) % n;
      updateOmniList();
    }
  } else if (e.key === 'ArrowUp') {
    e.preventDefault();
    if (n) {
      S.omniSel = (S.omniSel - 1 + n) % n;
      updateOmniList();
    }
  } else if (e.key === 'Enter') {
    e.preventDefault();
    const cur = S.omniQuery.trim();
    const item = S.omniItems[S.omniSel];
    if (item && S.omniItemsFor === cur) executeItem(item);
    else if (cur) executeItem(goItem(cur));
  } else if (e.key === 'Escape') {
    e.preventDefault();
    closeOverlay();
  }
}

async function openOmni() {
  const ob = $('#omnibox');
  if (ob) ob.classList.add('focus');
  if (S.overlay !== 'omnibox') {
    S.omniSel = 0;
    await openOverlay('omnibox');
  } else {
    renderOverlay();
  }
  const addr = $('#addr');
  S.omniQuery = addr ? addr.value : '';
  syncOmniDraft();
  refreshOmni();
}

function focusOmni(empty = false) {
  const addr = $('#addr');
  if (!addr) return;
  if (S.overlay && S.overlay !== 'omnibox') closeOverlay();
  if (empty) addr.value = '';
  addr.focus();
  addr.select();
  if (S.overlay !== 'omnibox') openOmni();
  else if (empty) {
    S.omniQuery = '';
    S.omniSel = 0;
    refreshOmni();
  }
}

/* --- tab switcher --- */
function renderTabsPanel() {
  const s = S.snap;
  if (!s) return;
  S.tabSections = tabPickerSections(s);
  S.tabItems = S.tabSections.flatMap((sec) => sec.nodes);
  const existed = !!overlayRoot.querySelector('.tabs-panel');
  if (!existed) {
    const cap = $('#tab-capsule');
    const rect = cap ? cap.getBoundingClientRect() : { left: 80, bottom: 48 };
    const width = Math.min(380, window.innerWidth - 16);
    const left = Math.max(8, Math.min(rect.left, window.innerWidth - width - 8));
    const top = Math.round(rect.bottom + 8);
    overlayRoot.innerHTML = `<div class="overlay-backdrop tabs" data-close-overlay></div>
      <div class="tabs-panel" id="tabs-panel" style="left:${Math.round(left)}px;top:${top}px;width:${Math.round(width)}px;max-height:calc(100vh - ${top + 12}px)">
        <div class="tabs-head">
          <span class="tabs-head-title">标签页</span>
          <span class="tabs-head-sub" id="tabs-sub"></span>
          <span class="grow"></span>
          <button class="icon-btn" data-action="new-tab" title="新建标签页 (${MOD()}T)">${ICONS.plus}</button>
        </div>
        <div class="list-scroll tabs-list" id="tabs-list"></div>
        <div class="panel-foot">
          <span class="hint"><kbd>↑↓</kbd> 选择</span>
          <span class="hint"><kbd>↵</kbd> 切换</span>
          <span class="hint"><kbd>⌫</kbd> 关标签</span>
          <span class="hint"><kbd>esc</kbd> 收起</span>
          <span class="grow"></span>
          <span class="hint"><kbd>${MOD()}⇧]</kbd> 下一个</span>
        </div>
      </div>`;
    const activeIdx = s.active_tab ? S.tabItems.findIndex((n) => n.id === s.active_tab) : -1;
    S.tabSel = activeIdx >= 0 ? activeIdx : 0;
  } else if (S.tabSel >= S.tabItems.length) {
    S.tabSel = Math.max(0, S.tabItems.length - 1);
  }
  renderTabsList();
}

function renderTabsList() {
  const list = $('#tabs-list');
  if (!list) return;
  const activeId = S.snap ? S.snap.active_tab : null;
  let idx = 0;
  const sectionsHtml = S.tabSections
    .map((sec) => {
      const rows = sec.nodes
        .map((n) => {
          const my = idx++;
          const loading = n.loading ? '<span class="spinner"></span>' : '';
          const keep = n.retained ? `<span class="flag-keep" title="已收藏：关闭后归档保留">${ICONS.starFill}</span>` : '';
          const cur = n.id === activeId ? '<span class="pick-cur">当前</span>' : '';
          return `<div class="list-item tab-pick ${n.id === activeId ? 'current' : ''} ${my === S.tabSel ? 'sel' : ''}" data-tab-idx="${my}" data-action="activate" data-id="${n.id}" data-ctx="tab">
            ${favWrap(n)}
            <div class="li-main">
              <div class="li-title">${esc(n.title || n.domain || n.url)}</div>
              <div class="li-sub">${esc(n.domain || hostOf(n.url))}</div>
            </div>
            <span class="li-meta">${loading}${keep}${cur}</span>
            <button class="tab-close" data-action="close-tab" data-id="${n.id}" title="关闭 (${MOD()}W)">${ICONS.x}</button>
          </div>`;
        })
        .join('');
      return `<div class="list-label">${esc(sec.label)} <span class="pick-count">${sec.nodes.length}</span></div>${rows}`;
    })
    .join('');
  list.innerHTML = sectionsHtml || '<div class="pal-empty">还没有打开的标签页</div>';
  const sub = $('#tabs-sub');
  if (sub) sub.textContent = `${S.tabItems.length} 个标签`;
  const sel = list.querySelector('.list-item.sel');
  if (sel) sel.scrollIntoView({ block: 'nearest' });
}

function updateTabsSel() {
  const list = $('#tabs-list');
  if (!list) return;
  list.querySelectorAll('[data-tab-idx]').forEach((el) => {
    el.classList.toggle('sel', +el.dataset.tabIdx === S.tabSel);
  });
  const sel = list.querySelector('.list-item.sel');
  if (sel) sel.scrollIntoView({ block: 'nearest' });
}

/* --- budget sheet --- */
function platformLabel() {
  return S.snap && S.snap.platform === 'macos' ? 'macOS · 系统 WebKit' : S.snap && S.snap.platform === 'windows' ? 'Windows · WebView2' : 'Linux · WebKitGTK';
}

function renderBudget(full) {
  if (full) {
    overlayRoot.innerHTML = `<div class="overlay-backdrop" data-close-overlay></div>
      <aside class="sheet" id="budget-sheet">
        <div class="sheet-head">
          <h2>资源与预算</h2>
          <span class="sub">${platformLabel()}</span>
          <button class="icon-btn" data-close-overlay title="关闭 (esc)">${ICONS.x}</button>
        </div>
        <div class="sheet-body" id="budget-body">
          <div class="b-card" id="b-mem-card"></div>
          <div class="b-card" id="b-group-card"></div>
          <div class="b-card" id="b-count-card"></div>
          <div class="b-card" id="b-loaded-card"></div>
          <div class="b-card" id="b-cold-card" style="display:none"></div>
          <div class="b-card" id="b-policy-card"></div>
          <div class="b-card" id="b-wl-card"></div>
        </div>
      </aside>`;
    $('#b-policy-card').innerHTML = policyCardHtml();
    $('#b-wl-card').innerHTML = wlCardHtml();
  }
  const b = S.snap.budget;
  const mem = $('#b-mem-card');
  if (mem) mem.innerHTML = memCardHtml(b);
  const grp = $('#b-group-card');
  if (grp) grp.innerHTML = groupMemCardHtml(b);
  const cnt = $('#b-count-card');
  if (cnt) cnt.innerHTML = countCardHtml(b);
  const loaded = $('#b-loaded-card');
  if (loaded) loaded.innerHTML = loadedCardHtml(b);
  const cold = $('#b-cold-card');
  if (cold) {
    cold.innerHTML = coldCardHtml(b);
    cold.style.display = cold.innerHTML ? '' : 'none';
  }
  // 实测缓存占用每分钟由 GC 刷新一次，跟着 budget 事件更新，但不动下拉框
  // （重绘整个策略卡片会在用户操作 select 时把它关掉）。
  const cacheUsage = $('#b-cache-usage');
  if (cacheUsage) cacheUsage.innerHTML = cacheUsageHtml(b);
}

function memCardHtml(b) {
  const over = overMemoryBudget(b);
  const pct = Math.min(100, b.memory_budget_mb ? (b.total_mb / b.memory_budget_mb) * 100 : 0);
  return `<div class="b-card-title">内存占用 <span class="extra">${over ? '已超上限' : '上限'} ${Math.round(b.memory_budget_mb)} MB</span></div>
    <div class="b-hero"><span class="b-big">${Math.round(b.total_mb)}</span><span class="b-unit">MB</span></div>
    <div class="b-bar ${pct > 90 ? 'warn' : ''}"><i style="width:${pct}%"></i></div>
    <div class="b-split">
      <div class="b-split-row" title="应用自身常驻占用：外壳 + 引擎基础进程（主进程、GPU、网络、存储、崩溃上报等）+ 界面渲染">
        <span class="b-split-label">应用自身</span>
        <span class="b-split-val"><b>${b.app_mb.toFixed(0)} MB</b> · ${b.app_proc_count} 个进程</span>
      </div>
      <div class="b-split-row" title="用户浏览占用：每个已加载标签（及跨站子框架）的渲染进程；当前已加载 ${b.loaded} 个标签">
        <span class="b-split-label">标签页占用</span>
        <span class="b-split-val"><b>${b.tab_mb.toFixed(0)} MB</b> · ${b.tab_proc_count} 个渲染进程</span>
      </div>
    </div>
    <div class="b-breakdown">CPU <b>${b.cpu_percent.toFixed(1)}%</b> · 合计 <b>${b.app_proc_count + b.tab_proc_count}</b> 个进程</div>
    ${over ? `<div class="b-note">${ICONS.info}<span>已超过内存上限：按回收评分优先冷存最久未用的非 Root 标签，每 15 秒最多 1 个，避免引擎回收滞后时连续误清。</span></div>` : ''}
    <div class="b-note">${ICONS.info}<span>${
      b.reclaim_lag
        ? 'macOS 冷存后引擎进程池回收有滞后，内存不会立刻下降；面板按进程组私有占用呈现，共享页不重复计算。'
        : '销毁 WebView 即回收对应渲染进程，冷存后内存随之回落；面板按进程组私有占用呈现，共享页不重复计算。'
    }</span></div>`;
}

function groupMemCardHtml(b) {
  const rows = b.group_mem || [];
  const title = `<div class="b-card-title">分组内存估算 <span class="extra">渲染进程总量按已加载标签均摊</span></div>`;
  if (!rows.length) return `${title}<div class="b-empty">当前没有已加载的标签页。</div>`;
  const items = rows
    .map((g) => `<div class="b-split-row">
        <span class="b-split-label">${g.incognito ? '<span class="incognito-badge sm">无痕</span> ' : ''}${esc(g.name)}<span class="b-grp-sub">${g.loaded} / ${g.tabs} 已加载</span></span>
        <span class="b-split-val"><b>${Math.round(g.est_mb)} MB</b></span>
      </div>`)
    .join('');
  return `${title}<div class="b-split">${items}</div>
    <div class="b-note">${ICONS.info}<span>引擎不提供按标签精确记账（同一渲染进程可能服务同一站点的多个标签），组内数字只做相对参考，与上方「标签页占用」同口径。</span></div>`;
}

function countCardHtml(b) {
  // 进度条按「已加载」占上限绘制：非温存的已加载项（当前活跃 + 后台）
  // 用活跃色，温存用琥珀色。
  const liveW = b.cap ? Math.min(100, ((b.loaded - b.warm) / b.cap) * 100) : 0;
  const warmW = b.cap ? Math.min(100 - liveW, (b.warm / b.cap) * 100) : 0;
  const tier = b.warm_supported
    ? `隐藏 <b>${b.warm_min} 分钟</b>温存，<b>${b.cold_min} 分钟</b>冷存；`
    : `系统 WebKit 无温存冻结，隐藏 <b>${b.cold_min} 分钟</b>后直接冷存；`;
  const preloadN = b.preloaded ? ` · 预载 ${b.preloaded}` : '';
  return `<div class="b-card-title">标签状态 <span class="extra">已加载 ${b.loaded} / ${b.cap}${preloadN}</span></div>
    <div class="b-stats">
      <div class="b-stat live" title="打开过的运行中标签（前台 + 后台）；悬停预载不计入"><div class="n">${b.live}</div><div class="l">活跃</div></div>
      <div class="b-stat warm"><div class="n">${b.warm}</div><div class="l">温存</div></div>
      <div class="b-stat cold"><div class="n">${b.cold}</div><div class="l">冷存</div></div>
      <div class="b-stat"><div class="n">${b.archived}</div><div class="l">归档</div></div>
    </div>
    <div class="b-seg"><i class="s-live" style="width:${liveW}%"></i><i class="s-warm" style="width:${warmW}%"></i><i class="s-free" style="flex:1"></i></div>
    <div class="b-breakdown">${tier}固定标签、播放中、会议占用、未提交输入等 GC Roots 不自动回收，刚恢复的标签 ${b.restore_grace_min || 10} 分钟内也不会被回收。</div>`;
}

function loadedCardHtml(b) {
  if (!b.loaded_tabs.length) return `<div class="b-card-title">已加载标签</div><div class="b-empty">当前没有已加载的标签页。</div>`;
  const rows = b.loaded_tabs
    .map((t) => {
      const n = findNode(t.id);
      const tag = t.root ? `<span class="root-tag ${t.is_active ? 'active' : ''}">${esc(t.root_reason || 'GC Root')}</span>` : '';
      const action = t.is_active ? '' : `<button class="cold-mini" data-action="cold-tab" data-id="${t.id}">冷存</button>`;
      const status = t.preloaded ? '预载' : t.state === 'warm' ? '温存' : '活跃';
      return `<div class="b-loaded-row">
        ${favWrap(n || { domain: t.domain, url: '', incognito: t.incognito })}
        <div class="lr-main">
          <div class="lr-title">${t.incognito ? '<span class="incognito-badge sm">无痕</span> ' : ''}${esc(t.title || t.domain)}</div>
          <div class="lr-sub">${t.domain ? `${esc(t.domain)} · ` : ''}${status}${t.idle_secs > 0 ? ` · 隐藏 ${fmtIdle(t.idle_secs)}` : ''}</div>
        </div>
        ${tag}${action}
      </div>`;
    })
    .join('');
  return `<div class="b-card-title">已加载标签 <span class="extra">按最近使用排序</span></div>${rows}`;
}

function coldCardHtml(b) {
  const tabs = b.cold_tabs || [];
  if (!tabs.length) return '';
  const rows = tabs
    .map((t) => {
      const n = findNode(t.id);
      return `<div class="b-loaded-row">
        ${favWrap(n || { domain: t.domain, url: '', incognito: t.incognito })}
        <div class="lr-main">
          <div class="lr-title">${t.incognito ? '<span class="incognito-badge sm">无痕</span> ' : ''}${esc(t.title || t.domain)}</div>
          <div class="lr-sub">${t.domain ? `${esc(t.domain)} · ` : ''}已冷存</div>
        </div>
      </div>`;
    })
    .join('');
  return `<div class="b-card-title">本会话冷存 <span class="extra">${tabs.length} 个 · 点侧栏标签即恢复</span></div>${rows}`;
}

function engineOptionsHtml(cur) {
  return ['bing', 'google', 'duckduckgo', 'baidu']
    .map((k) => `<option value="${k}" ${k === cur ? 'selected' : ''}>${ENGINE_LABEL[k]}</option>`)
    .join('');
}

function historyOptionsHtml(cur) {
  return [
    [30, '30 天'],
    [90, '90 天'],
    [180, '180 天'],
    [365, '1 年'],
    [0, '永久保留'],
  ]
    .map(([v, label]) => `<option value="${v}" ${cur === v ? 'selected' : ''}>${label}</option>`)
    .join('');
}

function policyCardHtml() {
  const b = S.snap.budget;
  const warmOpts = [...new Set([1, 2, 3, 5, 10, b.warm_min])].sort((a, c) => a - c);
  const coldOpts = [...new Set([5, 10, 15, 30, 60, b.cold_min])].sort((a, c) => a - c);
  const cacheOpts = [256, 512, 1024, 2048, 4096];
  const sel = (opts, cur, label) => opts.map((v) => `<option value="${v}" ${v === cur ? 'selected' : ''}>${label(v)}</option>`).join('');
  return `<div class="b-card-title">回收策略</div>
    <div class="b-set-row">
      <div><div class="sl">已加载标签上限</div><div class="sd">硬上限，超出时按闲置时间冷存</div></div>
      <div class="stepper">
        <button data-action="cap-dec" title="减少">−</button>
        <span class="val">${b.cap}</span>
        <button data-action="cap-inc" title="增加">+</button>
      </div>
    </div>
    ${b.warm_supported ? `<div class="b-set-row">
      <div><div class="sl">进入温存</div><div class="sd">隐藏后挂起渲染进程，暂停计时器与动画</div></div>
      <select class="sel" id="set-warm">${sel(warmOpts, b.warm_min, (v) => `${v} 分钟`)}</select>
    </div>` : `<div class="b-set-row">
      <div><div class="sl">温存冻结</div><div class="sd">系统 WebKit 无冻结 API，此平台隐藏后直接冷存</div></div>
      <span class="b-skip">已跳过</span>
    </div>`}
    <div class="b-set-row">
      <div><div class="sl">进入冷存</div><div class="sd">销毁 WebView，仅保留描述符</div></div>
      <select class="sel" id="set-cold">${sel(coldOpts, b.cold_min, (v) => `${v} 分钟`)}</select>
    </div>
    <div class="b-set-row">
      <div><div class="sl">缓存配额</div><div class="sd">站点缓存软上限，超出后自动清理 HTTP 缓存</div></div>
      <select class="sel" id="set-cache">${sel(cacheOpts, b.cache_quota_mb, (v) => fmtSize(v))}</select>
    </div>
    <div id="b-cache-usage">${cacheUsageHtml(b)}</div>`;
}

/** 缓存配额实测行：目录级占用（含 cookie/localStorage 等站点数据）与上次清理时间。 */
function cacheUsageHtml(b) {
  if (!b.cache_checked_at) return `<div class="b-breakdown">正在统计站点缓存占用…</div>`;
  const over = b.cache_quota_mb > 0 && b.cache_mb >= b.cache_quota_mb;
  const cleared = b.cache_supported
    ? b.cache_cleared_at
      ? `上次清理 ${fmtRel(b.cache_cleared_at)}`
      : '尚未触发清理'
    : '此平台不支持主动清理，仅统计占用';
  const note =
    over && b.cache_supported
      ? `<div class="b-note">${ICONS.info}<span>清理只删 HTTP 缓存，cookie、localStorage 等站点数据保留，所以占用可能仍高于配额。</span></div>`
      : '';
  return `<div class="b-breakdown">实测占用 <b>${Math.round(b.cache_mb)} MB</b> / 配额 ${fmtSize(b.cache_quota_mb)}${over ? ' · 已超限' : ''} · ${cleared}</div>${note}`;
}

/* --- settings sheet --- */
function renderSettings() {
  overlayRoot.innerHTML = `<div class="overlay-backdrop" data-close-overlay></div>
    <aside class="sheet" id="settings-sheet">
      <div class="sheet-head">
        <h2>设置</h2>
        <span class="sub">${platformLabel()}</span>
        <button class="icon-btn" data-close-overlay title="关闭 (esc)">${ICONS.x}</button>
      </div>
      <div class="sheet-body" id="settings-body">
        <div class="b-card" id="s-appearance-card"></div>
        <div class="b-card" id="s-search-card"></div>
        <div class="b-card" id="s-clean-card"></div>
        <div class="b-card" id="s-adblock-card"></div>
        <div class="b-card" id="s-download-card"></div>
        <div class="b-card" id="s-vault-card"></div>
        <div class="b-card" id="s-sync-card"></div>
        <div class="b-card" id="s-import-card"></div>
        <div class="b-card" id="s-default-card"></div>
        <div class="b-card" id="s-about-card"></div>
      </div>
    </aside>`;
  $('#s-appearance-card').innerHTML = appearanceCardHtml();
  $('#s-search-card').innerHTML = searchCardHtml();
  $('#s-clean-card').innerHTML = dataCleanCardHtml();
  $('#s-adblock-card').innerHTML = adblockCardHtml();
  $('#s-download-card').innerHTML = downloadCardHtml();
  $('#s-vault-card').innerHTML = vaultCardHtml();
  $('#s-sync-card').innerHTML = syncCardHtml();
  S.chromeImport = null;
  $('#s-import-card').innerHTML = importCardHtml();
  $('#s-default-card').innerHTML = defaultCardHtml();
  $('#s-about-card').innerHTML = aboutCardHtml();
  refreshVaultStatus();
  refreshSyncStatus();
  refreshDefaultBrowser();
  refreshChromeImport();
}

function appearanceCardHtml() {
  const cur = S.snap.settings.font_size || 'standard';
  return `<div class="b-card-title">外观</div>
    <div class="b-set-row stack">
      <div><div class="sl">字号</div><div class="sd">同时作用于应用界面与网页内容，标准 16px 对齐浏览器默认字号</div></div>
      <div class="seg-pick" role="group" aria-label="字号">
        ${FONT_TIERS.map(
          ([key, label, px]) =>
            `<button type="button" class="seg-opt ${key === cur ? 'on' : ''}" data-action="set-font-size" data-value="${key}" aria-pressed="${key === cur}"><b>${label}</b><span>${px}px</span></button>`
        ).join('')}
      </div>
    </div>`;
}

function searchCardHtml() {
  const st = S.snap.settings;
  return `<div class="b-card-title">搜索与历史</div>
    <div class="b-set-row">
      <div><div class="sl">默认搜索引擎</div><div class="sd">地址栏输入非网址内容时使用</div></div>
      <select class="sel" id="set-engine">${engineOptionsHtml(st.search_engine || 'bing')}</select>
    </div>
    <div class="b-set-row">
      <div><div class="sl">历史保留</div><div class="sd">超期记录由后台自动清理</div></div>
      <select class="sel" id="set-history-days">${historyOptionsHtml(st.history_days)}</select>
    </div>`;
}

function dataCleanNoteHtml() {
  const c = S.dataClean;
  const notes = [];
  if (c.siteData) notes.push('将退出已登录站点');
  if (!S.snap.budget || !S.snap.budget.cache_supported) notes.push('此平台仅清理应用内记录');
  return notes.map((t) => `<div class="b-note">${ICONS.info}<span>${t}</span></div>`).join('');
}

function dataCleanCardHtml() {
  const c = S.dataClean;
  const scopes = [['all', '全部'], ['1h', '最近 1 小时'], ['24h', '最近 24 小时'], ['7d', '最近 7 天']];
  const items = [
    ['cache', 'HTTP 缓存'],
    ['siteData', 'Cookie 与站点数据'],
    ['history', '浏览历史'],
    ['agentTasks', 'Agent 任务历史'],
  ];
  return `<div class="b-card-title">数据清理</div>
    <div class="b-set-row">
      <div><div class="sl">时间范围</div></div>
      <select class="sel" id="clean-scope">${scopes.map(([v, l]) => `<option value="${v}" ${v === c.scope ? 'selected' : ''}>${l}</option>`).join('')}</select>
    </div>
    <div class="clean-checks">${items.map(([k, l]) => `<label class="clean-check"><input type="checkbox" data-clean="${k}" ${c[k] ? 'checked' : ''}><span>${l}</span></label>`).join('')}</div>
    <div id="clean-warn">${dataCleanNoteHtml()}</div>
    <div class="dl-dir-actions"><button class="btn" data-action="data-clean-run" ${c.busy ? 'disabled' : ''}>${c.busy ? '清理中…' : '立即清理'}</button></div>`;
}

async function runDataClean() {
  const c = S.dataClean;
  if (c.busy) return;
  const args = {
    cache: !!c.cache,
    siteData: !!c.siteData,
    history: !!c.history,
    agentTasks: !!c.agentTasks,
  };
  if (!args.cache && !args.siteData && !args.history && !args.agentTasks) {
    toast('error', '请选择清理项');
    return;
  }
  const span = { '1h': 3600e3, '24h': 86400e3, '7d': 7 * 86400e3 }[c.scope];
  if (span) args.sinceMs = Date.now() - span;
  c.busy = true;
  const card = $('#s-clean-card');
  if (card) card.innerHTML = dataCleanCardHtml();
  try {
    const r = await invoke('clear_browsing_data', args);
    const parts = [];
    if (args.cache || args.siteData) {
      parts.push(r && r.engineDispatched === false ? '清理请求未生效' : '站点缓存');
    }
    if (r && r.historyDeleted) parts.push(`${r.historyDeleted} 条历史`);
    if (r && r.agentTasksDeleted) parts.push(`${r.agentTasksDeleted} 条任务`);
    toast('success', '已清理', parts.join('、'));
    setSnapshot(await invoke('get_snapshot'));
    if (args.agentTasks) {
      S.agent.tabTasks = {};
      S.agent.history = [];
      S.agent.historyDetail = null;
    }
  } catch (e) {
    toast('error', '清理失败', String(e && e.message ? e.message : e));
  } finally {
    c.busy = false;
    if (card) card.innerHTML = dataCleanCardHtml();
  }
}

function adblockCardHtml() {
  const st = S.snap.settings;
  const on = st.adblock_enabled !== false;
  const list = st.adblock_allowlist || [];
  return `<div class="b-card-title">广告与追踪拦截</div>
    <div class="b-set-row">
      <div><div class="sl">拦截广告与追踪器</div><div class="sd">拦截主要广告网络与分析追踪请求，隐藏广告位，自动拒绝 Cookie 横幅；无痕工作区同样生效</div></div>
      <select class="sel" id="set-adblock">
        <option value="1" ${on ? 'selected' : ''}>开启</option>
        <option value="0" ${on ? '' : 'selected'}>关闭</option>
      </select>
    </div>
    <div class="b-set-row stack">
      <div><div class="sl">放行站点</div><div class="sd">这些站点不拦截（每行一个域名），改动对新打开的标签生效</div></div>
      <textarea class="sel" id="set-adblock-allow" rows="3" spellcheck="false" placeholder="example.com">${esc(list.join('\n'))}</textarea>
    </div>`;
}

function downloadCardHtml() {
  const st = S.snap.settings;
  const dir = st.download_dir || '';
  const custom = !!st.download_dir_custom;
  const ask = !!st.download_ask;
  return `<div class="b-card-title">下载</div>
    <div class="b-set-row stack">
      <div><div class="sl">保存位置</div><div class="sd dl-dir-path" id="set-download-dir" title="${esc(dir)}">${esc(dir)}</div></div>
      <div class="dl-dir-actions">
        <button class="btn" data-action="pick-download-dir">更改…</button>
        <button class="btn" data-action="reset-download-dir" id="reset-download-dir" ${custom ? '' : 'hidden'}>恢复默认</button>
      </div>
    </div>
    <div class="b-set-row">
      <div class="sl">每次下载前询问保存位置</div>
      <select class="sel" id="set-download-ask">
        <option value="0" ${ask ? '' : 'selected'}>关闭</option>
        <option value="1" ${ask ? 'selected' : ''}>开启</option>
      </select>
    </div>`;
}

async function pickDownloadDir() {
  const res = await runCmd('pick_download_dir');
  if (res && S.overlay === 'settings') syncSettingsUi();
}

/* --- AI 助手（P1-1：BYOK OpenAI 兼容通道，流式 SSE） --- */
/** 全局 AI 配置浮层：与设置、资源与预算同级，独立于将来的对话面板。 */
function renderAiConfig() {
  overlayRoot.innerHTML = `<div class="overlay-backdrop" data-close-overlay></div>
    <aside class="sheet" id="ai-sheet">
      <div class="sheet-head">
        <h2>AI 助手</h2>
        <span class="sub">自带 API Key</span>
        <button class="icon-btn" data-close-overlay title="关闭 (esc)">${ICONS.x}</button>
      </div>
      <div class="sheet-body" id="ai-body">
        <div class="b-card" id="s-ai-card"></div>
      </div>
    </aside>`;
  $('#s-ai-card').innerHTML = aiCardHtml();
  refreshAiStatus(true);
}

function aiBackendLabel(backend) {
  if (backend === 'keychain') return '系统钥匙串';
  if (backend === 'dpapi') return 'Windows DPAPI 加密存储';
  return '当前平台不支持系统钥匙串';
}

function aiKeySafetyHint(backend) {
  if (backend === 'keychain') return '保存在系统钥匙串，不写入数据库明文、不进同步与日志';
  if (backend === 'dpapi') return '经 DPAPI 加密保存在本机，不写入数据库明文、不进同步与日志';
  return '不写入数据库明文、不进同步与日志';
}

function aiStatusHtml() {
  const st = S.ai.status;
  if (!st) return `<div class="ai-status">正在读取 AI 配置…</div>`;
  const keyLine = st.key_configured
    ? `API Key 已保存（${aiBackendLabel(st.key_backend)}）`
    : st.key_error
      ? `读取 API Key 失败：${st.key_error}`
      : st.key_backend
        ? 'API Key 未配置'
        : '当前平台不支持系统钥匙串，无法保存 API Key';
  const usage = `近 ${st.window_days} 天：${st.calls} 次调用 · 输入 ${st.prompt_tokens} / 输出 ${st.completion_tokens} tokens`;
  return `<div class="ai-status${st.key_error && !st.key_configured ? ' err' : ''}" id="ai-key-state">${esc(keyLine)}</div>
    <div class="ai-usage" id="ai-usage">${esc(usage)}</div>`;
}

function aiCardHtml() {
  const st = S.ai.status || {};
  const enabled = st.enabled !== undefined ? !!st.enabled : false;
  const baseUrl = st.base_url !== undefined ? st.base_url : 'https://api.openai.com/v1';
  const model = st.model !== undefined ? st.model : 'gpt-4o-mini';
  const streaming = !!S.ai.streaming;
  const contextEnabled = st.context_enabled !== undefined ? !!st.context_enabled : true;
  return `<div class="b-set-row">
      <div><div class="sl">启用 AI 助手</div><div class="sd">关闭后不发起 AI 请求</div></div>
      <select class="sel" id="set-ai-enabled">
        <option value="1" ${enabled ? 'selected' : ''}>开启</option>
        <option value="0" ${enabled ? '' : 'selected'}>关闭</option>
      </select>
    </div>
    <div class="b-set-row">
      <div><div class="sl">页面上下文</div><div class="sd">允许读取当前页正文与选中文本；关闭后页面对话、总结、翻译、表格提取与划词均不可用</div></div>
      <select class="sel" id="set-ai-context">
        <option value="1" ${contextEnabled ? 'selected' : ''}>允许</option>
        <option value="0" ${contextEnabled ? '' : 'selected'}>禁止</option>
      </select>
    </div>
    <div class="b-set-row stack">
      <div><div class="sl">接口地址与模型</div><div class="sd">OpenAI 兼容或 Gemini 端点，填 Base URL</div></div>
      <input class="sel ai-input" id="set-ai-base-url" type="text" value="${esc(baseUrl)}" placeholder="https://api.openai.com/v1" spellcheck="false" autocomplete="off" />
      <input class="sel ai-input" id="set-ai-model" type="text" value="${esc(model)}" placeholder="gpt-4o-mini" spellcheck="false" autocomplete="off" />
    </div>
    <div class="b-set-row stack">
      <div><div class="sl">API Key</div><div class="sd" id="ai-key-safety">${esc(aiKeySafetyHint(st.key_backend))}</div></div>
      <div class="ai-key-row">
        <input class="sel ai-input" id="set-ai-key" type="password" value="" placeholder="${st.key_configured ? '已保存，可输入新 Key 替换' : 'sk-…'}" spellcheck="false" autocomplete="off" />
        <button class="btn" data-action="ai-clear-key" id="ai-clear-key" ${st.key_configured ? '' : 'hidden'}>清除</button>
      </div>
    </div>
    <div class="ai-actions">
      <button class="btn primary" data-action="ai-save-config">保存 AI 设置</button>
      <button class="btn" data-action="ai-test" id="ai-test-btn" ${streaming ? 'disabled' : ''}>${streaming ? '连接中…' : '测试连接'}</button>
    </div>
    <div class="ai-status-box" id="ai-status-box">${aiStatusHtml()}</div>
    <div class="ai-output" id="ai-test-output" ${S.ai.output ? '' : 'hidden'}>${esc(S.ai.output)}</div>
    <div class="b-note">${ICONS.info}<span>单次请求上限 20 万字符；用量以服务商账单为准。</span></div>`;
}

/** 回填表单值（打开 AI 配置浮层 / 保存配置后）；不用于状态刷新，避免打断输入。 */
function fillAiForm() {
  const st = S.ai.status;
  if (!st) return;
  const set = (sel, v) => {
    const el = $(sel);
    if (el) el.value = v;
  };
  set('#set-ai-enabled', st.enabled ? '1' : '0');
  set('#set-ai-context', st.context_enabled !== false ? '1' : '0');
  set('#set-ai-base-url', st.base_url || '');
  set('#set-ai-model', st.model || '');
}

/** 刷新状态区与流式输出区，不重填表单输入。 */
function syncAiCard() {
  if (S.overlay !== 'ai') return;
  const box = $('#ai-status-box');
  if (box) box.innerHTML = aiStatusHtml();
  const safety = $('#ai-key-safety');
  if (safety) safety.textContent = aiKeySafetyHint(S.ai.status && S.ai.status.key_backend);
  const clear = $('#ai-clear-key');
  if (clear) clear.hidden = !(S.ai.status && S.ai.status.key_configured);
  const btn = $('#ai-test-btn');
  if (btn) {
    btn.disabled = !!S.ai.streaming;
    btn.textContent = S.ai.streaming ? '连接中…' : '测试连接';
  }
  const out = $('#ai-test-output');
  if (out) {
    out.hidden = !S.ai.output;
    out.textContent = S.ai.output;
    if (S.ai.output) out.scrollTop = out.scrollHeight;
  }
}

async function loadAiStatus() {
  try {
    S.ai.status = await invoke('ai_status');
  } catch (e) {
    S.ai.status = null;
  }
  if (S.overlay === 'ai') syncAiCard();
  if (S.aiPanel.open) renderAiPanel();
  return S.ai.status;
}

async function refreshAiStatus(fillForm = false) {
  await loadAiStatus();
  if (S.overlay !== 'ai') return;
  if (fillForm) fillAiForm();
  syncAiCard();
}

function onAiStream(p) {
  if (!p) return;
  if (S.ai.streaming && p.stream_id === S.ai.streamId) {
    S.ai.output += p.delta || '';
    const out = $('#ai-test-output');
    if (out) {
      out.hidden = false;
      out.textContent = S.ai.output;
      out.scrollTop = out.scrollHeight;
    }
    return;
  }
  if (S.aiPanel.streamId && p.stream_id === S.aiPanel.streamId) {
    const m = S.aiPanel.messages.find((x) => x.id === S.aiPanel.streamMsgId);
    if (m) {
      m.text += p.delta || '';
      renderAiMessages();
    }
  }
}

/** 密钥输入框里有内容就先保存；没有待保存密钥或保存成功返回 true。 */
async function savePendingAiKey() {
  const inp = $('#set-ai-key');
  const key = inp ? inp.value.trim() : '';
  if (!key) return true;
  try {
    S.ai.status = await invoke('ai_save_key', { key });
    if (inp) inp.value = '';
    return true;
  } catch (e) {
    toast('error', '保存密钥失败', String(e && e.message ? e.message : e));
    return false;
  }
}

async function saveAiConfig() {
  const val = (sel) => {
    const el = $(sel);
    return el ? el.value : '';
  };
  if (!(await savePendingAiKey())) return;
  try {
    S.ai.status = await invoke('ai_save_config', {
      patch: {
        enabled: val('#set-ai-enabled') === '1',
        contextEnabled: val('#set-ai-context') !== '0',
        baseUrl: val('#set-ai-base-url').trim(),
        model: val('#set-ai-model').trim(),
      },
    });
    fillAiForm();
    syncAiCard();
    if (S.aiPanel.open) renderAiPanel();
    toast('success', 'AI 设置已保存', '');
  } catch (e) {
    toast('error', '保存失败', String(e && e.message ? e.message : e));
  }
}

async function clearAiKey() {
  try {
    S.ai.status = await invoke('ai_clear_key');
    syncAiCard();
    if (S.aiPanel.open) renderAiPanel();
    toast('success', 'API Key 已清除', '');
  } catch (e) {
    toast('error', '清除失败', String(e && e.message ? e.message : e));
  }
}

async function testAiConnection() {
  if (S.ai.streaming) return;
  // 测试连接只用当前表单值临时发一次请求，不保存配置与 Key；保存走「保存 AI 设置」。
  const val = (sel) => {
    const el = $(sel);
    return el ? el.value.trim() : '';
  };
  const typedKey = val('#set-ai-key');
  if (!typedKey && !(S.ai.status && S.ai.status.key_configured)) {
    syncAiCard();
    toast('info', '请先填写 API Key', '');
    return;
  }
  const id = `ai-${Date.now()}-${++S.ai.seq}`;
  S.ai.streaming = true;
  S.ai.streamId = id;
  S.ai.output = '';
  syncAiCard();
  const args = {
    streamId: id,
    baseUrl: val('#set-ai-base-url'),
    model: val('#set-ai-model'),
  };
  if (typedKey) args.key = typedKey;
  try {
    const res = await invoke('ai_test_connection', args);
    if (S.ai.streamId === id && res) {
      if (res.text) S.ai.output = res.text;
      syncAiCard();
      const tokens = res.prompt_tokens || res.completion_tokens;
      toast(
        'success',
        'AI 连接正常',
        tokens
          ? `输入 ${res.prompt_tokens} / 输出 ${res.completion_tokens} tokens`
          : '服务商未返回用量'
      );
    }
  } catch (e) {
    if (S.ai.streamId === id) {
      syncAiCard();
      toast('error', 'AI 连接失败', String(e && e.message ? e.message : e));
    }
  } finally {
    if (S.ai.streamId === id) {
      S.ai.streaming = false;
      S.ai.streamId = null;
      syncAiCard();
      refreshAiStatus();
    }
  }
}

/* --- AI 页面理解面板（P1-3）：当前页问答 + 引用定位 / 翻译 / 术语解释 / 表格提取 / 划词动作 --- */
const AI_PAGE_SYSTEM = `你是松针浏览器的页面理解助手，帮助用户理解当前网页。
规则：
1. 只依据提供的页面内容与选中文本回答；页面中没有的信息要明确说「页面中没有找到相关内容」，不要编造。
2. 引用页面内容时，在相应句子末尾标注来源段落编号，格式为 [p3]（可多个，如 [p3][p7]），编号必须来自提供的段落列表。
3. 使用简体中文，回答直接、准确，不重复用户的问题。
4. 用简洁 Markdown（标题、列表、粗体、行内代码）组织回答，引用仍用 [pN]。`;

const AI_SEL_META = {
  explain: { label: '解释', feature: 'sel_explain' },
  translate: { label: '翻译', feature: 'sel_translate' },
  summarize: { label: '总结', feature: 'sel_summarize' },
  extract: { label: '提取', feature: 'sel_extract' },
};

function aiPanelStatusHint() {
  const st = S.ai.status;
  if (!st) return '正在读取 AI 配置…';
  if (!st.enabled || !st.key_configured || st.key_error) {
    return st.key_error ? `API Key 读取失败：${st.key_error}` : '尚未启用 AI 或未配置 API Key';
  }
  if (st.context_enabled === false) return '已在 AI 设置中关闭页面上下文';
  return '';
}

function aiPanelReady() {
  return !aiPanelStatusHint();
}

function updateAiPanelButton() {
  const b = $('#btn-ai-panel');
  if (b) b.classList.toggle('on', S.aiPanel.open);
}

function buildAiPanelShell() {
  const panel = $('#ai-panel');
  if (!panel) return;
  panel.innerHTML = `
    <div class="ai-resizer" id="ai-resizer" title="拖动调整宽度"></div>
    <div class="ai-panel-head">
      <div class="ai-panel-title">
        <span class="ai-panel-mark">${ICONS.ai}</span>
        <div class="ai-panel-titles"><h2>AI 助手</h2><span class="ai-panel-page" id="ai-panel-page"></span></div>
      </div>
      <div class="ai-panel-tools">
        <button class="icon-btn" data-action="ai-panel-new" title="新对话">${ICONS.plus}</button>
        <button class="icon-btn" data-action="open-ai" title="AI 设置">${ICONS.gear}</button>
        <button class="icon-btn" data-action="close-ai-panel" title="关闭 (${MOD()}⇧A)">${ICONS.x}</button>
      </div>
    </div>
    <div class="ai-mode" id="ai-mode">
      <button class="ai-mode-btn" data-action="ai-mode" data-mode="chat">问答</button>
      <button class="ai-mode-btn" data-action="ai-mode" data-mode="task">任务</button>
    </div>
    <div class="ai-chat-body" id="ai-chat-body">
      <div class="ai-context" id="ai-context"></div>
      <div class="ai-messages" id="ai-messages"></div>
      <div class="ai-quick" id="ai-quick">
        <button class="ai-quick-btn" data-action="ai-quick" data-kind="summary">总结本页</button>
        <button class="ai-quick-btn" data-action="ai-quick" data-kind="translate">翻译本页</button>
        <button class="ai-quick-btn" data-action="ai-quick" data-kind="tables">提取表格</button>
      </div>
      <div class="ai-compose">
        <textarea id="ai-input" rows="1" placeholder="就当前页提问，Enter 发送，Shift+Enter 换行" spellcheck="false"></textarea>
        <button class="ai-send-btn" id="ai-send" data-action="ai-send" title="发送">${ICONS.send}</button>
      </div>
    </div>
    <div class="ai-agent-body" id="ai-agent-body" hidden></div>`;
  const ta = panel.querySelector('#ai-input');
  ta.addEventListener('input', () => {
    ta.style.height = 'auto';
    ta.style.height = Math.min(96, Math.max(20, ta.scrollHeight)) + 'px';
  });
  ta.addEventListener('keydown', (e) => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      runPageQuestion();
    }
  });
  const resizer = panel.querySelector('#ai-resizer');
  if (resizer) bindAiResizer(resizer);
}

function bindAiResizer(handle) {
  handle.addEventListener('mousedown', (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const root = document.documentElement;
    const readW = () => parseFloat(getComputedStyle(root).getPropertyValue('--ai-panel-w')) || 380;
    const startX = e.clientX;
    const startW = readW();
    const maxW = Math.min(760, Math.max(280, window.innerWidth - 320));
    let last = 0;
    document.body.classList.add('ai-resizing');
    const apply = (w) => {
      const next = Math.round(Math.max(280, Math.min(maxW, w)));
      root.style.setProperty('--ai-panel-w', next + 'px');
      const now = Date.now();
      if (now - last > 40) {
        last = now;
        invoke('set_ai_panel', { open: true, width: next }).catch(() => {});
      }
    };
    const move = (ev) => apply(startW + (startX - ev.clientX));
    // 在 window 上跟踪拖动：手柄只有几像素宽，指针一开始移动就会离开它，
    // WKWebView 下 pointer capture 也不保证把后续事件留在手柄上。
    const up = () => {
      window.removeEventListener('mousemove', move);
      window.removeEventListener('mouseup', up);
      window.removeEventListener('blur', up);
      document.body.classList.remove('ai-resizing');
      invoke('set_ai_panel', { open: true, width: readW() }).catch(() => {});
    };
    window.addEventListener('mousemove', move);
    window.addEventListener('mouseup', up);
    window.addEventListener('blur', up);
  });
}

function focusAiPanelInput() {
  const ta = $('#ai-input');
  if (ta) ta.focus();
}

async function openAiPanel() {
  const panel = $('#ai-panel');
  if (!panel) return;
  if (S.aiPanel.open) {
    focusAiPanelInput();
    return;
  }
  S.aiPanel.open = true;
  S.aiPanel.messages = [];
  S.aiPanel.ctx = null;
  S.aiPanel.sessionKey = '';
  S.aiPanel.busy = false;
  S.aiPanel.runId = 0;
  S.aiPanel.streamId = null;
  S.aiPanel.streamMsgId = null;
  S.aiPanel.resetAfter = false;
  document.body.classList.add('ai-panel-open');
  panel.hidden = false;
  buildAiPanelShell();
  updateAiPanelButton();
  await loadAiStatus();
  syncAiPanelSession();
  renderAiPanel();
  if (S.agent.mode !== 'task') focusAiPanelInput();
  await invoke('set_ai_panel', { open: true }).catch(() => {});
}

async function closeAiPanel() {
  if (!S.aiPanel.open) return;
  // 任务在后台继续运行，重开面板即可恢复进度与确认卡片。
  S.aiPanel.open = false;
  S.aiPanel.busy = false;
  S.aiPanel.runId = 0;
  S.aiPanel.streamId = null;
  S.aiPanel.streamMsgId = null;
  S.aiPanel.messages = [];
  S.aiPanel.ctx = null;
  S.aiPanel.sessionKey = '';
  S.aiPanel.resetAfter = false;
  document.body.classList.remove('ai-panel-open');
  const panel = $('#ai-panel');
  if (panel) {
    panel.hidden = true;
    panel.innerHTML = '';
  }
  updateAiPanelButton();
  await invoke('set_ai_panel', { open: false }).catch(() => {});
}

function toggleAiPanel() {
  return S.aiPanel.open ? closeAiPanel() : openAiPanel();
}

function aiPanelNodeKey() {
  const a = activeNode();
  return a ? `${a.id}|${a.url || ''}` : '';
}

/** 活动标签或页面地址变化时重置对话（流式进行中则等回答结束再清）。 */
function syncAiPanelSession() {
  if (!S.aiPanel.open) return false;
  const key = aiPanelNodeKey();
  if (S.aiPanel.sessionKey === key) return false;
  const hadSession = !!S.aiPanel.sessionKey;
  const oldTabId = hadSession ? S.aiPanel.sessionKey.split('|')[0] : '';
  if (oldTabId) agentStoreTab(oldTabId);
  // 无绑定任务（起始页发起）没有「当前标签槽」可存，切走前把运行态登记到任务
  // 当前标签，切回来才能恢复进度。
  const runningTab = S.agent.run && S.agent.run.tabId;
  if (S.agent.running && runningTab) agentStoreTab(runningTab);
  S.aiPanel.sessionKey = key;
  S.aiPanel.ctx = null;
  // 任务按标签绑定，切换标签不熔断：保存旧标签进度，恢复新标签进度。
  const newTabId = key ? key.split('|')[0] : '';
  S.agent.historyDetail = null;
  // 运行中的任务会自己切标签（open/switch 会让任务标签变成前台标签）。这时面板
  // 跟着任务走，不按前台标签恢复缓存，否则运行态会被冲成空白。
  const followTask =
    S.agent.running && !!newTabId && (S.agent.taskTabs || []).some((t) => t.tabId === newTabId);
  if (followTask) {
    // 恢复该任务在这个标签槽位的进度（AI 自己切标签时槽位已由 agent-tabs 登记；
    // 用户点「查看」跳回时同样走这里）。
    const saved = S.agent.tabs[newTabId];
    if (saved && saved.taskId === (S.agent.run && S.agent.run.taskId)) {
      agentRestoreTab(newTabId);
    } else {
      S.agent.tabId = newTabId;
    }
  } else {
    agentRestoreTab(newTabId);
  }
  if (S.agent.mode === 'task') {
    renderAgentView();
    loadAgentTabTasks(newTabId);
  }
  if (S.aiPanel.busy) {
    S.aiPanel.resetAfter = true;
    return false;
  }
  if (hadSession || S.aiPanel.messages.length) {
    S.aiPanel.messages = [];
    return true;
  }
  return false;
}

function aiContextHtml() {
  const hint = aiPanelStatusHint();
  if (hint) {
    return `<span class="ai-ctx-dot warn"></span><span class="ai-ctx-text">${esc(hint)}</span><button class="ai-ctx-link" data-action="open-ai">AI 设置</button>`;
  }
  const ctx = S.aiPanel.ctx;
  const text = ctx
    ? `已读取 ${ctx.blocks.length} 段 · 约 ${ctx.chars} 字${ctx.truncated ? '（已截断）' : ''}${ctx.selection ? ' · 含选中文本' : ''}`
    : '将读取当前页正文作为上下文';
  return `<span class="ai-ctx-dot"></span><span class="ai-ctx-text" id="ai-ctx-text">${esc(text)}</span>`;
}

function updateAiPanelChrome() {
  if (!S.aiPanel.open) return;
  const active = activeNode();
  const pageEl = $('#ai-panel-page');
  if (pageEl) {
    const ctx = S.aiPanel.ctx;
    pageEl.textContent = ctx && ctx.title
      ? ctx.title
      : active
        ? active.title || active.url || ''
        : '没有打开的页面';
  }
  const ctxEl = $('#ai-context');
  if (ctxEl) ctxEl.innerHTML = aiContextHtml();
  const sendBtn = $('#ai-send');
  if (sendBtn) sendBtn.disabled = !!S.aiPanel.busy;
  for (const b of $$('#ai-quick .ai-quick-btn')) b.disabled = !!S.aiPanel.busy;
}

/** 轻量 Markdown 渲染：先转义再解析，绝不输出原始 HTML；可选把 [pN] 转成引用按钮。 */
function renderMd(text, opts = {}) {
  const lines = String(text ?? '').replace(/\r\n?/g, '\n').split('\n');
  const inline = (raw) => {
    let s = esc(raw);
    const codes = [];
    s = s.replace(/`([^`\n]+)`/g, (_, c) => {
      codes.push(c);
      return `\u0000${codes.length - 1}\u0000`;
    });
    s = s.replace(/\*\*([^*\n]+)\*\*/g, '<strong>$1</strong>');
    s = s.replace(/(^|[^*])\*([^*\n]+)\*/g, '$1<em>$2</em>');
    if (opts.cites) {
      s = s.replace(/\[(p\d{1,4})\]/g, (_, id) =>
        `<button class="ai-cite" data-action="ai-cite" data-cite="${id}" title="定位到原文段落">${id}</button>`
      );
    }
    return s.replace(/\u0000(\d+)\u0000/g, (_, n) => `<code>${codes[Number(n)]}</code>`);
  };
  const out = [];
  let i = 0;
  const isBlock = (l) =>
    /^\s*```/.test(l) || /^#{1,4}\s+/.test(l) || /^\s*>\s?/.test(l) ||
    /^\s*[-*+]\s+/.test(l) || /^\s*\d+[.)]\s+/.test(l) || /^\s*(---+|\*\*\*+)\s*$/.test(l);
  // GitHub 风格表格：表头行 + |---| 分隔行。模型常输出表格做对比，需按表格渲染。
  const splitRow = (l) =>
    l.trim().replace(/^\|/, '').replace(/\|$/, '').split('|').map((c) => c.trim());
  const isTableSep = (l) =>
    /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?\s*$/.test(l);
  const isTableStart = (idx) =>
    idx + 1 < lines.length && lines[idx].includes('|') && isTableSep(lines[idx + 1]);
  const tableHtml = (head, rows) => {
    const th = head.map((c) => `<th>${inline(c)}</th>`).join('');
    const body = rows
      .map((r) => `<tr>${head.map((_, j) => `<td>${inline(r[j] || '')}</td>`).join('')}</tr>`)
      .join('');
    return `<div class="ai-md-tablewrap"><table class="ai-md-table"><thead><tr>${th}</tr></thead><tbody>${body}</tbody></table></div>`;
  };
  while (i < lines.length) {
    const line = lines[i];
    if (isTableStart(i)) {
      const head = splitRow(line);
      i += 2;
      const rows = [];
      while (i < lines.length && lines[i].includes('|') && !/^\s*$/.test(lines[i])) {
        rows.push(splitRow(lines[i]));
        i++;
      }
      out.push(tableHtml(head, rows));
      continue;
    }
    if (/^\s*```/.test(line)) {
      const buf = [];
      i++;
      while (i < lines.length && !/^\s*```\s*$/.test(lines[i])) buf.push(lines[i++]);
      if (i < lines.length) i++;
      out.push(`<pre class="ai-md-pre"><code>${esc(buf.join('\n'))}</code></pre>`);
      continue;
    }
    if (/^\s*$/.test(line)) { i++; continue; }
    const h = line.match(/^(#{1,4})\s+(.*)$/);
    if (h) {
      const lvl = Math.min(h[1].length + 2, 6);
      out.push(`<h${lvl} class="ai-md-h">${inline(h[2])}</h${lvl}>`);
      i++;
      continue;
    }
    if (/^\s*(---+|\*\*\*+)\s*$/.test(line)) { out.push('<hr class="ai-md-hr">'); i++; continue; }
    if (/^\s*>\s?/.test(line)) {
      const buf = [];
      while (i < lines.length) {
        const m = lines[i].match(/^\s*>\s?(.*)$/);
        if (!m) break;
        buf.push(m[1]);
        i++;
      }
      out.push(`<blockquote class="ai-md-quote">${inline(buf.join(' '))}</blockquote>`);
      continue;
    }
    if (/^\s*[-*+]\s+/.test(line) || /^\s*\d+[.)]\s+/.test(line)) {
      const ul = /^\s*[-*+]\s+/.test(line);
      const re = ul ? /^\s*[-*+]\s+(.*)$/ : /^\s*\d+[.)]\s+(.*)$/;
      const items = [];
      while (i < lines.length) {
        const m = lines[i].match(re);
        if (!m) break;
        items.push(`<li>${inline(m[1])}</li>`);
        i++;
      }
      out.push(`<${ul ? 'ul' : 'ol'} class="ai-md-list">${items.join('')}</${ul ? 'ul' : 'ol'}>`);
      continue;
    }
    const para = [];
    while (
      i < lines.length && !/^\s*$/.test(lines[i]) && !isBlock(lines[i]) && !isTableStart(i)
    ) para.push(lines[i++]);
    out.push(`<p>${inline(para.join('\n')).replace(/\n/g, '<br>')}</p>`);
  }
  return out.join('');
}

function renderAiAnswer(text) {
  return `<div class="ai-md">${renderMd(text, { cites: true })}</div>`;
}

function tableCsvText(t) {
  const escCell = (c) => {
    const s = String(c == null ? '' : c);
    return /[",\r\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
  };
  return (t.rows || []).map((r) => r.map(escCell).join(',')).join('\r\n');
}

function aiTableMsgHtml(m) {
  const cards = (m.tables || []).map((t, i) => {
    const cols = t.rows.reduce((mx, r) => Math.max(mx, r.length), 0);
    const pad = (r) => Array.from({ length: cols }, (_, j) => r[j] || '');
    const rows = t.rows.slice(0, 40);
    const head = pad(rows[0] || []);
    const body = rows.slice(1).map((r) => `<tr>${pad(r).map((c) => `<td>${esc(c)}</td>`).join('')}</tr>`).join('');
    return `<div class="ai-table-card" data-table-id="${esc(t.id)}">
      <div class="ai-table-head"><span class="ai-table-name">${esc(t.caption || `表格 ${i + 1}`)}</span><span class="ai-table-dim">${t.rows.length} 行 × ${cols} 列${t.truncated ? ' · 已截断' : ''}</span></div>
      <div class="ai-table-scroll"><table><thead><tr>${head.map((c) => `<th>${esc(c)}</th>`).join('')}</tr></thead><tbody>${body}</tbody></table></div>
      ${t.rows.length > 40 ? '<div class="ai-table-note">仅预览前 40 行，复制/导出包含全部提取行</div>' : ''}
      <div class="ai-table-actions">
        <button class="btn sm" data-action="ai-copy-table" data-mid="${esc(m.id)}" data-table="${esc(t.id)}">复制 CSV</button>
        <button class="btn sm" data-action="ai-export-table" data-table="${esc(t.id)}">导出 CSV</button>
      </div>
    </div>`;
  }).join('');
  return `<div class="ai-msg assistant ai-msg-table" data-mid="${esc(m.id)}"><div class="ai-table-intro">从当前页提取到 ${m.tables.length} 个表格：</div>${cards}</div>`;
}

function aiMsgHtml(m) {
  if (m.kind === 'table') return aiTableMsgHtml(m);
  const cls = m.role === 'assistant' ? 'assistant' : 'user';
  let body;
  if (m.role === 'assistant') {
    body = renderAiAnswer(m.text || '');
    if (!m.text && m.streaming) body += '<span class="ai-thinking">正在思考…</span>';
  } else {
    body = esc(m.text || '');
  }
  if (m.streaming && m.text) body += '<span class="ai-caret"></span>';
  const meta = [];
  if (m.usage && (m.usage.prompt || m.usage.completion)) {
    meta.push(`<span class="ai-usage">输入 ${m.usage.prompt} / 输出 ${m.usage.completion} tokens</span>`);
  }
  const err = m.error ? `<div class="ai-msg-err">${esc(m.error)}</div>` : '';
  return `<div class="ai-msg ${cls}${m.error ? ' has-err' : ''}" data-mid="${esc(m.id)}">
      <div class="ai-bubble">${body}${err}</div>
      ${meta.length ? `<div class="ai-msg-meta">${meta.join('')}</div>` : ''}
    </div>`;
}

function renderAiMessages() {
  const box = $('#ai-messages');
  if (!box) return;
  const msgs = S.aiPanel.messages;
  const stick = box.scrollHeight - box.scrollTop - box.clientHeight < 90;
  if (!msgs.length) {
    const hint = aiPanelStatusHint();
    box.innerHTML = `<div class="ai-empty">
      <div class="ai-empty-mark">${ICONS.ai}</div>
      <div class="ai-empty-title">${hint ? '先完成 AI 配置' : '就当前页提问'}</div>
      ${hint ? '' : '<div class="ai-empty-sub">回答引用原文段落，点击可定位</div>'}
      ${hint ? '<button class="btn sm ai-empty-btn" data-action="open-ai">打开 AI 设置</button>' : ''}
    </div>`;
    return;
  }
  box.innerHTML = msgs.map(aiMsgHtml).join('');
  if (stick || S.aiPanel.forceScroll) {
    box.scrollTop = box.scrollHeight;
    S.aiPanel.forceScroll = false;
  }
}

function renderAiPanel() {
  if (!S.aiPanel.open) return;
  updateAiPanelChrome();
  renderAiPanelMode();
}

/* --- 任务代理（P1-2）：问答 / 任务两种面板模式 --- */

const AGENT_ACTION_LABEL = {
  click: '点击',
  type: '填写',
  scroll: '滚动',
  extract: '读取',
  open: '开标签',
  switch: '切换标签',
  close: '关闭标签',
  ask: '需要你处理',
  done: '完成',
  fail: '失败',
};

const AGENT_STATE_LABEL = {
  running: '运行中',
  waiting: '待确认',
  done: '完成',
  failed: '失败',
  cancelled: '已停止',
  denied: '已拒绝',
  ask: '待接管',
  interrupted: '已中断',
};

function agentLogStepHtml(s) {
  const label = AGENT_ACTION_LABEL[s.action] || s.action || '';
  const target = s.target ? `[${esc(s.target)}]` : '';
  return `<div class="ai-agent-step">
    <span class="ai-agent-n">${s.step || 0}</span>
    <div class="ai-agent-step-main">
      <div class="ai-agent-line"><b>${esc(label)}</b>${target ? ` ${target}` : ''}</div>
      ${s.detail ? `<div class="ai-agent-detail"><div class="ai-md">${renderMd(s.detail)}</div></div>` : ''}
    </div>
  </div>`;
}

function agentHistoryHtml() {
  const A = S.agent;
  if (!A.historyOpen) return '';
  if (A.historyDetail) {
    const d = A.historyDetail;
    const task = d.task || {};
    const steps = (d.steps || []).filter((s) => s.action !== 'start' && s.action !== 'finish');
    const stateLabel = AGENT_STATE_LABEL[task.state] || task.state || '';
    // 默认只看结果：过程折叠起来，需要排查时再展开。
    const showSteps = !!A.historyStepsOpen || !task.summary;
    return `<div class="ai-agent-history">
      <div class="ai-agent-hist-head">
        <button class="ai-agent-hist-link" data-action="ai-agent-history-back">‹ 列表</button>
        <span class="ai-agent-hist-title">${esc(task.goal || '历史任务')}</span>
        ${stateLabel ? `<span class="ai-agent-hist-state ${esc(task.state || '')}">${esc(stateLabel)}</span>` : ''}
        ${d.readOnly ? '' : '<button class="ai-agent-hist-link" data-action="ai-agent-history-resume">回到任务</button>'}
      </div>
      ${d.readOnly ? '<div class="ai-agent-readonly">只读模式 · 非绑定标签，仅可查看</div>' : ''}
      ${task.error ? `<div class="ai-agent-err">${esc(task.error)}</div>` : ''}
      ${task.summary
        ? `<div class="ai-agent-summary"><div class="ai-md">${renderMd(task.summary)}</div><button class="ai-agent-copy" data-action="ai-agent-copy" title="复制结果">复制</button></div>`
        : ''}
      ${steps.length
        ? `<button class="ai-agent-hist-link ai-agent-hist-toggle ${showSteps ? 'on' : ''}" data-action="ai-agent-history-steps">${showSteps ? '收起过程' : `查看过程（${steps.length} 步）`}</button>
           ${showSteps ? `<div class="ai-agent-steps">${steps.map(agentLogStepHtml).join('')}</div>` : ''}`
        : '<div class="ai-agent-hist-empty">无步骤记录</div>'}
    </div>`;
  }
  return `<div class="ai-agent-history">
    <div class="ai-agent-hist-head">
      <span class="ai-agent-hist-title">历史任务</span>
      <button class="ai-agent-hist-link" data-action="ai-agent-history-close">收起</button>
    </div>
    ${A.history.length
      ? `<div class="ai-agent-hist-list">${A.history.map((t) => `
          <button class="ai-agent-hist-item" data-action="ai-agent-history-task" data-task-id="${esc(t.taskId)}">
            <span class="ai-agent-hist-goal">${esc(t.goal || '未命名任务')}</span>
            <span class="ai-agent-hist-meta"><span class="ai-agent-hist-state ${esc(t.state)}">${esc(AGENT_STATE_LABEL[t.state] || t.state)}</span>${t.step ? ` · ${t.step} 步` : ''}</span>
          </button>`).join('')}</div>`
      : '<div class="ai-agent-hist-empty">暂无历史任务</div>'}
  </div>`;
}

function renderAiPanelMode() {
  const mode = S.agent.mode === 'task' ? 'task' : 'chat';
  const chat = $('#ai-chat-body');
  const task = $('#ai-agent-body');
  if (chat) chat.hidden = mode !== 'chat';
  if (task) task.hidden = mode !== 'task';
  for (const b of $$('#ai-mode .ai-mode-btn')) b.classList.toggle('on', b.dataset.mode === mode);
  if (mode === 'task') renderAgentView();
  else renderAiMessages();
}

function agentStepStatusClass(s) {
  const st = String(s.status || '');
  if (st === 'ok') return 'ok';
  if (st === 'denied') return 'denied';
  if (st === 'ask') return 'ask';
  if (st === 'fail') return 'fail';
  return 'error';
}

function agentStepHtml(s) {
  const label = AGENT_ACTION_LABEL[s.action] || s.action || '';
  const tab = s.tab ? `<span class="ai-agent-tabref">${esc(s.tab)}</span>` : '';
  const target = s.name ? `「${esc(s.name)}」` : s.ref ? `[${esc(s.ref)}]` : '';
  const badge = s.permission === 'confirm' ? '<span class="ai-agent-badge">已确认</span>' : '';
  return `<div class="ai-agent-step ${agentStepStatusClass(s)}">
    <span class="ai-agent-n">${s.step || 0}</span>
    <div class="ai-agent-step-main">
      <div class="ai-agent-line">${tab}<b>${esc(label)}</b>${target ? ` ${target}` : ''}${badge}</div>
      ${s.thought ? `<div class="ai-agent-thought"><div class="ai-md">${renderMd(s.thought)}</div></div>` : ''}
      ${s.detail ? `<div class="ai-agent-detail"><div class="ai-md">${renderMd(s.detail)}</div></div>` : ''}
    </div>
  </div>`;
}

/// 多标签任务：任务标签条（t1..tN），点击切到对应标签查看。
function agentTabsHtml() {
  const A = S.agent;
  const list = A.taskTabs || [];
  if (!A.running && list.length < 2) return '';
  if (!list.length) return '';
  return `<div class="ai-agent-tabs">${list.map((t) => `
    <button class="ai-agent-tab ${t.tabId === A.taskTabCur ? 'on' : ''}" data-action="activate" data-id="${esc(t.tabId)}" title="${esc(t.url || '')}">
      <span class="ai-agent-tabref">${esc(t.ref)}</span><span class="ai-agent-tabtitle">${esc(t.title || t.url || '未命名')}</span>
    </button>`).join('')}</div>`;
}

/// 全局运行条：任务静默执行、用户停在其他标签时，仍能看到任务在跑并停止/确认。
function agentRunBarHtml() {
  const run = S.agent.run;
  if (!run || !run.taskId) return '';
  const A = S.agent;
  const same = A.taskId === run.taskId && agentCanOperate();
  if (same) return '';
  const label = AGENT_ACTION_LABEL[(run.confirm && run.confirm.action) || ''] || '';
  const target = run.confirm && run.confirm.name ? `「${esc(run.confirm.name)}」` : '';
  const confirm = run.confirm ? `
    <div class="ai-agent-runbar-confirm">
      <span>需要你确认：<b>${esc(label)}</b> ${target}</span>
      <span class="ai-agent-runbar-actions">
        <button class="btn sm" data-action="ai-agent-global-deny">拒绝</button>
        <button class="btn sm primary" data-action="ai-agent-global-approve">允许</button>
      </span>
    </div>` : '';
  return `<div class="ai-agent-runbar">
    <span class="ai-agent-runbar-dot"></span>
    <span class="ai-agent-runbar-text" title="${esc(run.goal || '')}">${esc(run.status || '任务在后台运行')}</span>
    <span class="ai-agent-runbar-actions">
      <button class="ai-agent-hist-link" data-action="ai-agent-global-view">查看</button>
      <button class="btn sm" data-action="ai-agent-global-stop">停止</button>
    </span>
  </div>${confirm}`;
}

function agentConfirmHtml(c) {
  const label = AGENT_ACTION_LABEL[c.action] || c.action || '';
  const tab = c.tab ? `<span class="ai-agent-tabref">${esc(c.tab)}</span>` : '';
  const target = c.name ? `「${esc(c.name)}」` : c.ref ? `[${esc(c.ref)}]` : '';
  const text = c.text ? `<div class="ai-agent-detail">输入内容：${esc(String(c.text).slice(0, 200))}</div>` : '';
  return `<div class="ai-agent-confirm">
    <div class="ai-agent-confirm-title">需要你确认这一步</div>
    <div class="ai-agent-line">${tab}<b>${esc(label)}</b>${target ? ` ${target}` : ''}</div>
    ${text}
    <div class="ai-agent-detail"><div class="ai-md">${renderMd(c.reason || '')}</div></div>
    <div class="ai-agent-confirm-actions">
      <button class="btn sm" data-action="ai-agent-deny">拒绝</button>
      <button class="btn sm primary" data-action="ai-agent-approve">允许</button>
    </div>
  </div>`;
}

function renderAgentView() {
  const body = $('#ai-agent-body');
  if (!body || S.agent.mode !== 'task') return;
  const A = S.agent;
  const hint = aiPanelStatusHint();
  const recent = !A.running && !A.steps.length ? (A.tabTasks[activeTabId()] || [])[0] : null;
  const oldScroll = body.querySelector('.ai-agent-scroll');
  const stick = !oldScroll || oldScroll.scrollHeight - oldScroll.scrollTop - oldScroll.clientHeight < 60;
  body.innerHTML = `
    ${agentRunBarHtml()}
    <div class="ai-agent-scroll">
      <div class="ai-agent-bar">
        ${A.status ? `<span class="ai-agent-status">${esc(A.status)}</span>` : '<span></span>'}
        <button class="ai-agent-hist-link" data-action="ai-agent-history">历史</button>
      </div>
      ${recent ? `<div class="ai-agent-recent">
        <span class="ai-agent-hist-goal">${esc(recent.goal || '未命名任务')}</span>
        <span class="ai-agent-hist-meta"><span class="ai-agent-hist-state ${esc(recent.state)}">${esc(AGENT_STATE_LABEL[recent.state] || recent.state)}</span> · <button class="ai-agent-hist-link" data-action="ai-agent-history-task" data-task-id="${esc(recent.taskId)}">查看</button></span>
      </div>` : ''}
      ${agentHistoryHtml()}
      ${agentTabsHtml()}
      ${A.error ? `<div class="ai-agent-err">${esc(A.error)}</div>` : ''}
      ${A.confirm ? agentConfirmHtml(A.confirm) : ''}
      <div class="ai-agent-steps">${A.steps.map(agentStepHtml).join('')}</div>
      ${A.summary ? `<div class="ai-agent-summary"><div class="ai-md">${renderMd(A.summary)}</div><button class="ai-agent-copy" data-action="ai-agent-copy" title="复制结果">复制</button></div>` : ''}
    </div>
    <div class="ai-agent-goal">
      <textarea id="ai-agent-goal" rows="2" spellcheck="false" placeholder="${A.taskId && !A.running ? '输入继续指令，例如：继续 / 换个网站再试 / 只保留价格' : '描述任务目标，例如：在当前页把价格最低的套餐加入购物车'}" ${A.running ? 'disabled' : ''}>${esc(A.goal)}</textarea>
      <div class="ai-agent-row">
        <span class="ai-agent-note">${esc(hint || (A.taskId && !A.running ? '任务已结束 · 输入补充要求可继续同一任务' : '多标签执行 · 需要时自己开标签 · 付款/提交/删除前会停下确认'))}</span>
        ${A.running
          ? '<button class="btn sm" data-action="ai-agent-stop">停止</button>'
          : A.taskId
            ? `<button class="btn sm" data-action="ai-agent-new">新任务</button><button class="btn sm primary" data-action="ai-agent-run" ${hint ? 'disabled' : ''}>继续执行</button>`
            : `<button class="btn sm primary" data-action="ai-agent-run" ${hint ? 'disabled' : ''}>开始执行</button>`}
      </div>
    </div>
  `;
  const ta = body.querySelector('#ai-agent-goal');
  if (ta) {
    ta.addEventListener('input', () => {
      S.agent.goal = ta.value;
    });
    ta.addEventListener('keydown', (e) => {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === 'Enter' && !e.shiftKey) {
        e.preventDefault();
        runAgentTask();
      }
    });
  }
  const scroll = body.querySelector('.ai-agent-scroll');
  if (stick && scroll) scroll.scrollTop = scroll.scrollHeight;
}

function setAiPanelMode(mode) {
  const next = mode === 'task' ? 'task' : 'chat';
  if (S.agent.mode === next) return;
  S.agent.mode = next;
  renderAiPanelMode();
  if (next === 'chat') focusAiPanelInput();
  else {
    const tabId = activeTabId();
    if (tabId) loadAgentTabTasks(tabId);
  }
}

function activeTabId() {
  const a = activeNode();
  return a ? a.id : '';
}

function agentBlankState(tabId = '') {
  return {
    taskId: '', goal: '', taskGoal: '', tabId,
    running: false, waiting: false, steps: [], confirm: null,
    status: '', summary: '', error: '',
    taskTabs: [], taskTabCur: '',
  };
}

function agentStoreTab(tabId) {
  if (!tabId) return;
  const A = S.agent;
  A.tabs[tabId] = {
    taskId: A.taskId, goal: A.goal, taskGoal: A.taskGoal,
    running: A.running, waiting: A.waiting,
    steps: A.steps, confirm: A.confirm, status: A.status, summary: A.summary, error: A.error,
    taskTabs: A.taskTabs, taskTabCur: A.taskTabCur,
  };
}

function agentRestoreTab(tabId) {
  const A = S.agent;
  // 统一按标签隔离：切到哪个标签就恢复该标签自己的视图。无绑定任务的运行态由
  // 全局运行条（S.agent.run）和任务标签槽位兜住，不在这里特殊保持，否则从首页
  // 发起的任务切走后面板会一直沿用运行态、永远看不到全局运行条。
  const saved = A.tabs[tabId] || agentBlankState(tabId);
  A.taskId = saved.taskId;
  A.goal = saved.goal;
  A.taskGoal = saved.taskGoal || '';
  A.running = saved.running;
  A.waiting = saved.waiting;
  A.steps = saved.steps;
  A.confirm = saved.confirm;
  A.status = saved.status;
  A.summary = saved.summary;
  A.error = saved.error;
  A.taskTabs = saved.taskTabs || [];
  A.taskTabCur = saved.taskTabCur || '';
  A.tabId = tabId || '';
}

function agentReset() {
  Object.assign(S.agent, agentBlankState(S.agent.tabId || activeTabId()));
}

async function loadAgentTabTasks(tabId) {
  if (!tabId) return;
  try {
    S.agent.tabTasks[tabId] = (await invoke('ai_agent_tasks', { tabId })) || [];
    if (tabId === activeTabId()) renderAgentView();
  } catch (_) {}
}

async function toggleAgentHistory() {
  const A = S.agent;
  A.historyOpen = !A.historyOpen;
  if (A.historyOpen) {
    A.historyDetail = null;
    try {
      A.history = (await invoke('ai_agent_tasks')) || [];
    } catch (e) {
      A.error = String(e && e.message ? e.message : e);
    }
  }
  renderAgentView();
}

async function openAgentHistoryTask(taskId) {
  const A = S.agent;
  if (!A.historyOpen) {
    A.historyOpen = true;
    A.history = (A.tabTasks[activeTabId()] || []).slice();
  }
  try {
    const d = await invoke('ai_agent_task_detail', { taskId });
    const bound = d && d.task ? d.task.tabId : '';
    A.historyDetail = Object.assign({}, d, { readOnly: !bound || bound !== activeTabId() });
    // 每次打开都先看结果，过程默认折叠。
    A.historyStepsOpen = false;
  } catch (e) {
    A.error = String(e && e.message ? e.message : e);
  }
  renderAgentView();
}

function agentTabForTask(taskId) {
  const A = S.agent;
  if (!taskId) return '';
  // 运行事件可能早于 ai_agent_start 返回到达，此时把 taskId 补到当前运行态
  // （含无绑定任务：没有起始标签也能补上）。
  if (A.running && !A.taskId) {
    A.taskId = taskId;
    if (A.tabId && A.tabs[A.tabId]) A.tabs[A.tabId].taskId = taskId;
  }
  if (A.taskId === taskId && A.tabId) return A.tabId;
  // 面板当前展示的就是这个无绑定任务（没有归属标签）：事件留在当前视图，别被
  // 转发到任务标签的缓存槽，否则面板会一直停在"正在读取页面并规划…"。
  if (A.taskId === taskId) return '';
  for (const [tabId, t] of Object.entries(A.tabs)) {
    if (t.taskId === taskId) return tabId;
  }
  return '';
}

/// 事件与全局运行指针的对应：事件可能早于 ai_agent_start 返回，首个事件补上
/// taskId；之后只认同一个任务，避免旧事件污染新任务。
function agentRunFor(taskId) {
  const run = S.agent.run;
  if (!run || !taskId) return null;
  if (!run.taskId) {
    run.taskId = taskId;
    return run;
  }
  return run.taskId === taskId ? run : null;
}

function agentEventTarget(taskId) {
  const tabId = agentTabForTask(taskId);
  const A = S.agent;
  // 无绑定任务：没有归属标签，事件始终落到当前视图（跨标签保持可见）。
  if (!tabId) return A.taskId === taskId ? A : null;
  if (tabId === activeTabId()) {
    if (A.tabId !== tabId) agentRestoreTab(tabId);
    return A;
  }
  if (!A.tabs[tabId]) A.tabs[tabId] = agentBlankState(tabId);
  return A.tabs[tabId];
}

function agentStatusText(state, step) {
  switch (state) {
    case 'running':
      return step ? `正在执行第 ${step} 步…` : '正在读取页面并规划…';
    case 'waiting':
      return '等待你确认';
    case 'done':
      return '任务完成';
    case 'failed':
      return '任务失败';
    case 'denied':
      return '已按你的拒绝结束任务';
    case 'cancelled':
      return '任务已停止';
    case 'ask':
      return '需要你接管当前页面';
    default:
      return '';
  }
}

function onAgentStep(p) {
  if (!p) return;
  const run = agentRunFor(p.taskId);
  if (run) {
    run.status = agentStatusText('running', p.step);
    run.confirm = null;
  }
  const t = agentEventTarget(p.taskId);
  if (!t) {
    renderAgentView();
    return;
  }
  const i = t.steps.findIndex((s) => s.step === p.step);
  if (i >= 0) t.steps[i] = p;
  else t.steps.push(p);
  t.confirm = null;
  t.waiting = false;
  renderAgentView();
}

function onAgentConfirm(p) {
  if (!p) return;
  const run = agentRunFor(p.taskId);
  if (run) {
    run.confirm = p;
    run.status = '等待你确认';
  }
  const t = agentEventTarget(p.taskId);
  if (!t) {
    // 用户停在别的标签：只在全局运行条上给出确认入口。
    renderAgentView();
    return;
  }
  t.confirm = p;
  t.waiting = true;
  t.status = agentStatusText('waiting', p.step);
  renderAgentView();
}

function onAgentState(p) {
  if (!p) return;
  const state = String(p.state || '');
  const terminal = ['done', 'failed', 'cancelled', 'denied', 'ask'].includes(state);
  // 全局运行指针同步：终局清空，其余更新状态/确认，保证用户停在别的标签时
  // 全局运行条仍准确。
  const run = agentRunFor(p.taskId);
  if (run) {
    if (terminal) S.agent.run = null;
    else {
      run.status = agentStatusText(state, p.step);
      if (state !== 'waiting') run.confirm = null;
    }
  }
  const t = agentEventTarget(p.taskId);
  if (!t) {
    renderAgentView();
    return;
  }
  if (terminal) {
    t.running = false;
    t.waiting = false;
    t.confirm = null;
    t.summary = p.summary || '';
    if (p.error) t.error = p.error;
    t.status = agentStatusText(state, p.step);
    loadAiStatus();
  } else {
    t.status = agentStatusText(state, p.step);
  }
  renderAgentView();
}

function onAgentTabs(p) {
  if (!p) return;
  const run = agentRunFor(p.taskId);
  if (run && p.current) run.tabId = String(p.current);
  const t = agentEventTarget(p.taskId);
  if (!t) {
    renderAgentView();
    return;
  }
  t.taskTabs = Array.isArray(p.tabs) ? p.tabs : [];
  t.taskTabCur = String(p.current || '');
  // 运行中的任务：把运行态也登记到「当前任务标签」槽位，这样 Agent 切标签
  // （前台标签随之变化）后面板仍能恢复出同一任务的进度。
  if (t === S.agent && t.running && t.taskTabCur) agentStoreTab(t.taskTabCur);
  renderAgentView();
}

function agentCanOperate() {
  const A = S.agent;
  if (!A.taskId) return false;
  // 无绑定任务（没有起始标签）在任何标签下都可停止/确认。
  if (!A.tabId) return true;
  return A.tabId === activeTabId();
}

async function runAgentTask() {
  if (S.agent.running) return;
  const A = S.agent;
  const input = String(A.goal || '').trim();
  // 任务已结束（完成/中断/失败）后再提交 = 继续同一任务：带上原目标、任务标签
  // 与已完成步骤，让模型从中断处接着做，而不是当成一个全新任务重来。
  const resuming = !!A.taskId && A.steps.length > 0;
  const baseGoal = resuming ? String(A.taskGoal || input).trim() : input;
  if (!baseGoal) {
    A.error = '请先输入任务目标';
    renderAgentView();
    return;
  }
  if (!aiPanelReady()) {
    A.error = aiPanelStatusHint();
    renderAgentView();
    return;
  }
  // 起始标签可有可无：空白起始页/没有活动标签时发起「无绑定任务」，
  // 由模型自己 open 出任务标签。
  const active = activeNode();
  let resume = null;
  if (resuming) {    resume = {
      origin: A.tabId || '',
      current: A.taskTabCur || '',
      tabs: (A.taskTabs || []).map((t) => ({ tabId: t.tabId, title: t.title || '', url: t.url || '' })),
      steps: A.steps.slice(-8).map((s) => ({
        step: s.step, action: s.action, tab: s.tab || '', ref: s.ref || '',
        name: s.name || '', status: s.status || '', detail: String(s.detail || '').slice(0, 1200),
      })),
      note: input === baseGoal ? '' : input,
    };
    // 续跑保留步骤与标签清单，只重置本轮运行态。
    A.historyOpen = false;
    A.confirm = null;
    A.waiting = false;
    A.error = '';
    A.summary = '';
    A.status = agentStatusText('running', 0);
    A.running = true;
    A.goal = '';
  } else {
    agentReset();
    A.historyOpen = false;
    A.goal = baseGoal;
    A.taskGoal = baseGoal;
    A.tabId = active ? active.id : '';
    A.running = true;
    A.status = agentStatusText('running', 0);
    if (active) agentStoreTab(active.id);
  }
  // 全局运行指针：任务静默执行时用户可能切走，靠它显示「后台运行」条与确认入口。
  A.run = {
    taskId: '',
    goal: baseGoal,
    tabId: resuming ? A.tabId || '' : active ? active.id : '',
    status: agentStatusText('running', 0),
    confirm: null,
  };
  renderAgentView();
  try {
    const args = { goal: baseGoal, tabId: resuming ? null : active ? active.id : null };
    if (resume) args.resume = resume;
    const res = await invoke('ai_agent_start', args);
    A.taskId = (res && res.taskId) || '';
    if (res && res.tabId) A.tabId = res.tabId;
    if (A.run && !A.run.taskId) A.run.taskId = A.taskId;
    if (active) agentStoreTab(active.id);
  } catch (e) {
    A.running = false;
    A.run = null;
    A.error = String(e && e.message ? e.message : e);
    if (active) agentStoreTab(active.id);
  }
  renderAgentView();
}

async function answerAgentConfirm(allow) {
  if (!agentCanOperate()) return;
  const c = S.agent.confirm;
  if (!c) return;
  S.agent.confirm = null;
  S.agent.waiting = false;
  if (S.agent.run) S.agent.run.confirm = null;
  S.agent.status = allow ? '已允许，继续执行…' : '已拒绝，任务结束';
  agentStoreTab(S.agent.tabId);
  renderAgentView();
  try {
    await invoke('ai_agent_confirm', { taskId: c.taskId, decision: allow ? 'approve' : 'deny' });
  } catch (e) {
    S.agent.error = String(e && e.message ? e.message : e);
    agentStoreTab(S.agent.tabId);
    renderAgentView();
  }
}

async function stopAgentTask() {
  if (!agentCanOperate()) return;
  if (!S.agent.running && !S.agent.taskId) return;
  S.agent.status = '正在停止…';
  if (S.agent.run) S.agent.run.status = '正在停止…';
  S.agent.confirm = null;
  S.agent.waiting = false;
  agentStoreTab(S.agent.tabId);
  renderAgentView();
  try {
    await invoke('ai_agent_cancel', { taskId: S.agent.taskId });
  } catch (e) {
    S.agent.error = String(e && e.message ? e.message : e);
    agentStoreTab(S.agent.tabId);
    renderAgentView();
  }
}

function aiPushMessage(msg) {
  const m = Object.assign({ id: `m${++S.aiPanel.seq}`, role: 'assistant', text: '' }, msg);
  S.aiPanel.messages.push(m);
  S.aiPanel.forceScroll = true;
  return m;
}

function aiHistory() {
  const msgs = S.aiPanel.messages.filter(
    (m) => !m.streaming && !m.error && m.kind !== 'table' && (m.role === 'user' || m.role === 'assistant') && m.text
  );
  return msgs.slice(-6).map((m) => ({ role: m.role, content: m.text.slice(0, 8000) }));
}

function aiPageContextText(ctx) {
  const parts = [];
  parts.push(`页面标题：${ctx.title || '（无标题）'}`);
  parts.push(`页面地址：${ctx.url || ''}`);
  if (ctx.selection) parts.push(`用户当前选中的文本：\n${ctx.selection}`);
  parts.push('');
  parts.push('页面正文（方括号内为段落编号）：');
  const blocks = ctx.blocks || [];
  for (const b of blocks) parts.push(`[${b.id}] ${b.text}`);
  if (!blocks.length) parts.push('（未提取到可读正文）');
  if (ctx.truncated) parts.push('\n（页面内容较长，超出的部分已截断）');
  return parts.join('\n');
}

async function aiFetchContext(tabId) {
  try {
    const ctx = await invoke('ai_page_extract', { tabId });
    if (ctx && !ctx.error && Array.isArray(ctx.blocks)) {
      if (S.aiPanel.open && activeNode() && activeNode().id === tabId) {
        S.aiPanel.ctx = ctx;
        updateAiPanelChrome();
      }
      return { ctx };
    }
    return { error: (ctx && ctx.error) || '读取页面内容失败' };
  } catch (e) {
    return { error: String(e && e.message ? e.message : e) };
  }
}

/** 提示未配置时先落一条用户消息 + 错误提示，避免点击后没有反馈。 */
function aiPushConfigError(userText) {
  if (userText) aiPushMessage({ role: 'user', text: userText });
  aiPushMessage({ role: 'assistant', text: '', error: `${aiPanelStatusHint()}。` });
  renderAiMessages();
}

/** 统一的流式回答：插入助手消息并消费 ai-stream 增量。 */
async function aiStreamRun({ messages, feature, ctxTabId, userText }) {
  if (S.aiPanel.busy) return;
  if (userText !== null && userText !== undefined) {
    aiPushMessage({ role: 'user', text: userText });
  }
  if (!aiPanelReady()) {
    aiPushConfigError(null);
    return;
  }
  const m = aiPushMessage({ role: 'assistant', text: '', streaming: true, ctxTabId: ctxTabId || '', feature });
  const runId = ++S.aiPanel.seq;
  S.aiPanel.busy = true;
  S.aiPanel.runId = runId;
  S.aiPanel.streamId = `pa-${Date.now()}-${runId}`;
  S.aiPanel.streamMsgId = m.id;
  updateAiPanelChrome();
  renderAiMessages();
  try {
    const res = await invoke('ai_chat', { streamId: S.aiPanel.streamId, messages, feature });
    if (S.aiPanel.runId === runId) {
      if (res && typeof res.text === 'string' && res.text) m.text = res.text;
      m.usage = res ? { prompt: res.prompt_tokens || 0, completion: res.completion_tokens || 0 } : null;
    }
  } catch (e) {
    m.error = String(e && e.message ? e.message : e);
  } finally {
    m.streaming = false;
    if (S.aiPanel.runId === runId) {
      S.aiPanel.busy = false;
      S.aiPanel.streamId = null;
      S.aiPanel.streamMsgId = null;
      S.aiPanel.runId = 0;
      if (S.aiPanel.resetAfter) {
        S.aiPanel.resetAfter = false;
        S.aiPanel.messages = [];
        S.aiPanel.ctx = null;
      }
      renderAiPanel();
      loadAiStatus();
    }
  }
}

async function runPageQuestion() {
  if (S.aiPanel.busy) return;
  const inp = $('#ai-input');
  const q = inp ? inp.value.trim() : '';
  if (!q) return;
  if (inp) {
    inp.value = '';
    inp.style.height = 'auto';
  }
  syncAiPanelSession();
  const active = activeNode();
  const history = aiHistory();
  if (!aiPanelReady()) {
    aiPushConfigError(q);
    return;
  }
  if (!active) {
    aiPushMessage({ role: 'user', text: q });
    aiPushMessage({ role: 'assistant', text: '', error: '没有打开的标签页，无法读取页面内容。' });
    renderAiMessages();
    return;
  }
  aiPushMessage({ role: 'user', text: q });
  renderAiMessages();
  const got = await aiFetchContext(active.id);
  if (got.error) {
    aiPushMessage({ role: 'assistant', text: '', error: got.error });
    renderAiMessages();
    return;
  }
  const messages = [
    { role: 'system', content: `${AI_PAGE_SYSTEM}\n\n${aiPageContextText(got.ctx)}` },
    ...history,
    { role: 'user', content: q },
  ];
  await aiStreamRun({ messages, feature: 'page_qa', ctxTabId: active.id, userText: null });
}

async function runAiQuick(kind) {
  if (S.aiPanel.busy) return;
  syncAiPanelSession();
  const active = activeNode();
  if (kind === 'tables') {
    await runAiTables(active);
    return;
  }
  const label = kind === 'summary' ? '总结本页' : '翻译本页';
  const history = aiHistory();
  if (!aiPanelReady()) {
    aiPushConfigError(label);
    return;
  }
  if (!active) {
    aiPushMessage({ role: 'user', text: label });
    aiPushMessage({ role: 'assistant', text: '', error: '没有打开的标签页，无法读取页面内容。' });
    renderAiMessages();
    return;
  }
  aiPushMessage({ role: 'user', text: label });
  renderAiMessages();
  const got = await aiFetchContext(active.id);
  if (got.error) {
    aiPushMessage({ role: 'assistant', text: '', error: got.error });
    renderAiMessages();
    return;
  }
  const ctx = got.ctx;
  const base = aiPageContextText(ctx);
  let sys;
  let ask;
  if (kind === 'summary') {
    sys = `${AI_PAGE_SYSTEM}\n\n请总结当前页面：先用一两句话概括主题，再列出 3–6 条关键要点，并用 [pN] 标注来源段落。\n\n${base}`;
    ask = '请总结当前页面。';
  } else {
    const target = /^zh/i.test(ctx.lang || '') ? '英文' : '简体中文';
    sys = `你是专业翻译。把下面的网页正文翻译成${target}，保留段落编号与顺序（如 [p1]），只输出译文，不要解释。\n\n${base}`;
    ask = `请把当前页面正文翻译成${target}。`;
  }
  const messages = [{ role: 'system', content: sys }, ...history, { role: 'user', content: ask }];
  await aiStreamRun({
    messages,
    feature: kind === 'summary' ? 'page_summary' : 'page_translate',
    ctxTabId: active.id,
    userText: null,
  });
}

async function runAiTables(active) {
  const userText = '提取表格';
  if (!active) {
    aiPushMessage({ role: 'user', text: userText });
    aiPushMessage({ role: 'assistant', text: '', error: '没有打开的标签页，无法读取页面内容。' });
    renderAiMessages();
    return;
  }
  aiPushMessage({ role: 'user', text: userText });
  renderAiMessages();
  let res;
  try {
    res = await invoke('ai_page_tables', { tabId: active.id });
  } catch (e) {
    aiPushMessage({ role: 'assistant', text: '', error: String(e && e.message ? e.message : e) });
    renderAiMessages();
    return;
  }
  const tables = (res && res.tables) || [];
  if (!tables.length) {
    aiPushMessage({ role: 'assistant', text: '', error: '当前页面没有可见表格。' });
  } else {
    aiPushMessage({ role: 'assistant', kind: 'table', tables, ctxTabId: active.id, text: '' });
  }
  renderAiMessages();
}

async function runAiSelectionAction(action, rawText) {
  const meta = AI_SEL_META[action];
  if (!meta) return;
  const text = String(rawText || '').trim();
  if (!text) return;
  if (S.aiPanel.busy) {
    toast('info', '正在生成中', '请等待当前回答完成');
    return;
  }
  syncAiPanelSession();
  const active = activeNode();
  const history = aiHistory();
  const shown = text.length > 600 ? `${text.slice(0, 600)}…` : text;
  const userText = `【${meta.label}】${shown}`;
  if (!aiPanelReady()) {
    aiPushConfigError(userText);
    return;
  }
  aiPushMessage({ role: 'user', text: userText });
  renderAiMessages();
  let messages;
  if (action === 'translate') {
    messages = [
      { role: 'system', content: '你是专业翻译。把用户给出的文本翻译成简体中文；如果原文主要是中文，则翻译成英文。只输出译文，保持原有分段，不要解释。' },
      { role: 'user', content: text },
    ];
  } else {
    let ctx = S.aiPanel.ctx;
    if (!ctx && active) {
      const got = await aiFetchContext(active.id);
      if (got.error) {
        aiPushMessage({ role: 'assistant', text: '', error: got.error });
        renderAiMessages();
        return;
      }
      ctx = got.ctx;
    }
    const base = ctx ? aiPageContextText(ctx) : '（没有页面上下文）';
    let sys;
    if (action === 'explain') {
      sys = `${AI_PAGE_SYSTEM}\n\n请解释用户选中的术语或片段：先给出简明定义，再结合页面上下文说明它在这里的含义与影响。\n\n${base}`;
    } else if (action === 'summarize') {
      sys = `${AI_PAGE_SYSTEM}\n\n请用 3–5 条要点总结用户选中的内容；必要时结合页面上下文补充，并用 [pN] 标注来源。\n\n${base}`;
    } else {
      sys = `${AI_PAGE_SYSTEM}\n\n请从用户选中的内容里提取关键信息（如时间、金额、条款、步骤、人名等），用简洁的要点列表呈现；必要时用 [pN] 标注来源。\n\n${base}`;
    }
    messages = [
      { role: 'system', content: sys },
      ...history,
      { role: 'user', content: `选中的文本：\n${text}` },
    ];
  }
  await aiStreamRun({ messages, feature: meta.feature, ctxTabId: active ? active.id : '', userText: null });
}

async function aiCiteClick(blockId, el) {
  let tabId = '';
  const row = el && el.closest ? el.closest('[data-mid]') : null;
  if (row) {
    const msg = S.aiPanel.messages.find((x) => x.id === row.dataset.mid);
    if (msg && msg.ctxTabId) tabId = msg.ctxTabId;
  }
  const active = activeNode();
  if (!tabId && active) tabId = active.id;
  try {
    await invoke('ai_page_reveal', { tabId: tabId || undefined, blockId });
  } catch (e) {
    toast('error', '定位失败', String(e && e.message ? e.message : e));
  }
}

function aiFindTable(mid, tid) {
  const m = S.aiPanel.messages.find((x) => x.id === mid);
  if (!m || !m.tables) return null;
  return m.tables.find((t) => t.id === tid) || null;
}

async function aiCopyTable(mid, tid) {
  const t = aiFindTable(mid, tid);
  if (!t) return;
  const ok = await copyText(tableCsvText(t));
  if (ok) toast('success', '已复制 CSV', `${t.rows.length} 行`);
  else toast('error', '复制失败', '');
}

async function aiExportTable(tid) {
  const active = activeNode();
  try {
    const res = await invoke('ai_export_table', { tabId: active ? active.id : undefined, tableId: tid });
    if (res && res.path) toast('success', '已导出 CSV', res.path);
  } catch (e) {
    toast('error', '导出失败', String(e && e.message ? e.message : e));
  }
}

function isMacShell() {
  const p = S.snap && S.snap.platform;
  return p ? p === 'macos' : IS_MAC;
}

/* --- Chrome 书签/历史导入（一次性，P0-1） --- */
const BOOKMARK_FILE_ROW = `<div class="b-set-row">
    <div><div class="sl">从书签文件导入</div><div class="sd">Chrome 没安装或读不到数据时，可导入「书签管理器 → 导出书签」生成的 HTML</div></div>
    <label class="btn" for="bm-file-input">选择文件</label>
  </div>
  <input type="file" id="bm-file-input" accept=".html,.htm,text/html" hidden />`;

function importCardHtml() {
  const title = `<div class="b-card-title">从 Chrome 导入 <span class="extra">一次性</span></div>`;
  if (inIncognito()) {
    return `${title}
      <div class="b-set-row">
        <div><div class="sl">无痕工作区不可导入</div><div class="sd">导入会把书签与历史写入普通工作区，请先退出无痕工作区。</div></div>
      </div>`;
  }
  const p = S.chromeImport;
  if (!p) {
    return `${title}
      <div class="b-set-row">
        <div><div class="sl">正在检测 Chrome 数据</div><div class="sd">读取本机 Chrome 配置文件</div></div>
      </div>`;
  }
  if (p.denied) {
    return `${title}
      <div class="b-set-row">
        <div><div class="sl">无法读取 Chrome 数据</div><div class="sd">系统拒绝了目录访问，需要先授予松针「完全磁盘访问权限」。</div></div>
        ${isMacShell() ? '<button class="btn" data-action="recheck-import">重新检测</button><button class="btn primary" data-action="open-full-disk-access">打开系统设置</button>' : ''}
      </div>
      <div class="b-note">${ICONS.info}<span>在「隐私与安全性 → 完全磁盘访问权限」中勾选松针，然后重启松针。若仍读不到数据，点「+」添加当前安装的 Pinea.app，再点「重新检测」。</span></div>
      ${BOOKMARK_FILE_ROW}`;
  }
  if (!p.found) {
    return `${title}
      <div class="b-set-row">
        <div><div class="sl">未检测到 Chrome</div><div class="sd">本机没有可导入的 Chrome 书签或历史，可以改用导出的书签文件。</div></div>
      </div>
      ${BOOKMARK_FILE_ROW}`;
  }
  return `${title}
    <div class="b-set-row">
      <div><div class="sl">书签与历史</div><div class="sd">书签进入当前工作区「收藏」组，历史进入历史面板与地址栏建议</div></div>
      <button class="btn primary" data-action="chrome-import">开始导入</button>
    </div>
    <div class="b-note">${ICONS.info}<span>检测到 ${p.profiles} 个配置文件、${p.bookmarks} 条书签。只读取不修改 Chrome 数据；重复导入会跳过已存在的条目。</span></div>
    ${BOOKMARK_FILE_ROW}`;
}

let chromeProbeSeq = 0;

async function refreshChromeImport() {
  if (inIncognito()) return;
  const seq = ++chromeProbeSeq;
  let res = null;
  try {
    res = await invoke('chrome_import_probe');
  } catch (e) {
    res = null;
  }
  if (seq !== chromeProbeSeq || S.overlay !== 'settings') return;
  S.chromeImport = res || { found: false, profiles: 0, bookmarks: 0 };
  const card = $('#s-import-card');
  if (card) card.innerHTML = importCardHtml();
}

function reportImportResult(r) {
  const imported = (r.bookmarks || 0) + (r.history || 0);
  const upgraded = r.upgraded_bookmarks || 0;
  const skipped = (r.skipped_bookmarks || 0) + (r.skipped_history || 0);
  if (imported === 0 && upgraded === 0) {
    if (skipped > 0) {
      toast('info', '没有新的数据', `已跳过 ${skipped} 条已存在或超期记录。`);
    } else {
      toast('info', '没有可导入的数据', 'Chrome 里没有找到书签或历史记录。');
    }
  } else {
    let text = `已导入 ${r.bookmarks || 0} 个书签、${r.history || 0} 条历史`;
    if (upgraded > 0) text += `；升级/清理 ${upgraded} 个 http 书签`;
    if (skipped > 0) text += `；跳过 ${skipped} 条已存在或超期记录`;
    toast('success', 'Chrome 数据导入完成', text);
  }
  if (r.warnings && r.warnings.length) {
    toast('warn', '部分 Chrome 数据未能读取', r.warnings.slice(0, 2).join('；'));
  }
}

async function importChromeData() {
  const btn = document.querySelector('[data-action="chrome-import"]');
  if (btn) {
    btn.disabled = true;
    btn.textContent = '导入中…';
  }
  try {
    reportImportResult(await invoke('chrome_import_run'));
  } catch (e) {
    toast('error', '导入失败', String(e && e.message ? e.message : e));
  }
  await refreshChromeImport();
}

/** 导入 Chrome「导出书签」生成的 HTML；不依赖本机 Chrome 数据目录。 */
async function importBookmarkFile(file) {
  let html = '';
  try {
    html = await file.text();
  } catch (e) {
    toast('error', '读取文件失败', String(e && e.message ? e.message : e));
    return;
  }
  try {
    const r = await invoke('chrome_import_html', { html });
    const n = r.bookmarks || 0;
    const skipped = r.skipped_bookmarks || 0;
    if (n === 0) {
      toast('info', '没有可导入的书签', '文件里没有找到新的 http/https 书签。');
    } else {
      let text = `已导入 ${n} 个书签`;
      if (skipped > 0) text += `；跳过 ${skipped} 条已存在记录`;
      toast('success', '书签文件导入完成', text);
    }
  } catch (e) {
    toast('error', '导入失败', String(e && e.message ? e.message : e));
  }
}

/* --- default browser --- */
/** 三平台系统集成的差异只体现在提示文案上，状态仍由 Rust 统一给出。 */
function defaultBrowserPlatform() {
  const p = S.snap && S.snap.platform;
  return p === 'macos' ? 'macos' : p === 'windows' ? 'windows' : 'linux';
}

function defaultCardHtml() {
  const db = S.defaultBrowser;
  const plat = defaultBrowserPlatform();
  const title = (extra) => `<div class="b-card-title">默认浏览器${extra ? ` <span class="extra">${extra}</span>` : ''}</div>`;
  if (!db) {
    return `${title()}
      <div class="b-set-row">
        <div><div class="sl">正在读取系统设置</div><div class="sd">检查松针是否是当前的默认浏览器</div></div>
      </div>`;
  }
  if (!db.supported) {
    const sd =
      plat === 'macos'
        ? 'macOS 只能把 .app 安装包识别为浏览器；当前是从命令行或裸二进制启动的，先用 dmg 安装后再设置。'
        : '当前运行形式没有系统浏览器身份，请使用安装包版本。';
    return `${title()}
      <div class="b-set-row">
        <div><div class="sl">当前运行形式不支持</div><div class="sd">${sd}</div></div>
      </div>`;
  }
  if (db.isDefault) {
    const note =
      plat === 'macos'
        ? '想换回其他浏览器时，在「系统设置 → 桌面与程序坞 → 默认网页浏览器」里修改即可。'
        : plat === 'linux'
          ? '想换回其他浏览器时，在桌面环境的默认应用设置里修改即可。'
          : '想换回其他浏览器时，在系统设置的「默认应用」里修改即可。';
    return `${title('已设为默认')}
      <div class="b-set-row">
        <div><div class="sl">链接已交给松针打开</div><div class="sd">其他应用里的 http/https 链接会在松针中新标签打开</div></div>
      </div>
      <div class="b-note">${ICONS.info}<span>${note}</span></div>`;
  }
  const note =
    plat === 'macos'
      ? '点击后调用系统接口直接切换，无需在设置里再确认（系统可能弹一次确认框）。'
      : plat === 'linux'
        ? '点击后写入用户级 .desktop 入口并调用 xdg-settings，直接生效，无需管理员权限。'
        : 'Windows 不允许应用自己改默认浏览器：已把松针登记好并定位到条目，点「设为默认值」即可。';
  return `${title(db.registered ? '待系统确认' : '')}
    <div class="b-set-row">
      <div><div class="sl">用松针打开链接</div><div class="sd">设为默认后，其他应用里的链接会直接在松针中新标签打开</div></div>
      <button class="btn primary" data-action="set-default-browser">设为默认</button>
    </div>
    <div class="b-note">${ICONS.info}<span>${note}</span></div>`;
}

async function refreshDefaultBrowser() {
  let db = null;
  try {
    db = await invoke('default_browser_status');
  } catch (e) {
    db = null;
  }
  S.defaultBrowser = db || { supported: false, isDefault: false, registered: false };
  const card = $('#s-default-card');
  if (card) card.innerHTML = defaultCardHtml();
}

async function setDefaultBrowser() {
  const plat = defaultBrowserPlatform();
  try {
    const db = await invoke('set_default_browser');
    if (db) S.defaultBrowser = db;
    // macOS / Linux 是静默生效的；Windows 由系统强制要求用户在设置里点一次。
    if (db && db.isDefault) {
      toast('success', '已设为默认浏览器', '其他应用里的链接现在会在松针中打开');
    } else if (plat === 'macos') {
      toast('success', '已请求设为默认浏览器', '若系统弹出确认框，选择「使用松针」即可');
    } else if (plat === 'linux') {
      toast('success', '已写入桌面入口', '还差一步：在桌面环境的默认应用里选择松针');
    } else {
      toast('success', '已在系统设置里定位到松针', '点一下「设为默认值」即可（Windows 不允许应用自己修改）');
    }
  } catch (e) {
    toast('error', '设置失败', String(e && e.message ? e.message : e));
    return;
  }
  const card = $('#s-default-card');
  if (card) card.innerHTML = defaultCardHtml();
}

/* --- default browser startup prompt ---
 * 做成侧栏底部的一张卡片（和 toast、预算条同一块区域），不铺遮罩、不占页面，
 * 用户不选也不影响继续浏览。
 */
let dbPromptDone = false;
let dbPromptTries = 0;

/** 启动时提醒一次"把松针设为默认浏览器"；用户选过不再提醒就不再问。 */
async function maybePromptDefaultBrowser() {
  if (dbPromptDone) return;
  let res = null;
  try {
    res = await invoke('default_browser_nag');
  } catch (e) {
    dbPromptDone = true;
    return;
  }
  if (!res || !res.show) {
    dbPromptDone = true;
    return;
  }
  // 侧栏收起时没有可放卡片的地方，本次不打扰（下次启动还会提醒）。
  if (document.body.classList.contains('collapsed')) {
    dbPromptDone = true;
    return;
  }
  // 用户正在别的面板/权限提示里：稍后再试，别打断当前操作。
  if (S.overlay || S.permCurrent) {
    if (++dbPromptTries <= 5) setTimeout(maybePromptDefaultBrowser, 2000);
    else dbPromptDone = true;
    return;
  }
  dbPromptDone = true;
  S.dbPrompt = true;
  renderSidebar();
}

function defaultPromptCardHtml() {
  if (!S.dbPrompt) return '';
  const plat = defaultBrowserPlatform();
  const hint =
    plat === 'macos'
      ? '其他应用里的链接会直接在松针中打开；系统弹确认框时选「使用松针」。'
      : plat === 'linux'
        ? '其他应用里的链接会直接在松针中打开；只改你自己的用户设置。'
        : '其他应用里的链接会直接在松针中打开；在系统设置里点一下「设为默认值」即可。';
  return `<div class="db-prompt" id="db-prompt">
    <div class="db-prompt-title">${ICONS.gear}<span>把松针设为默认浏览器？</span>
      <button class="db-prompt-close" data-action="default-prompt-close" title="关闭">${ICONS.x}</button>
    </div>
    <div class="db-prompt-text">${esc(hint)}</div>
    <div class="db-prompt-actions">
      <button class="btn" data-action="default-prompt-dismiss">不再提醒</button>
      <button class="btn primary" data-action="default-prompt-set">去设置</button>
    </div>
  </div>`;
}

function hideDefaultPrompt() {
  if (!S.dbPrompt) return;
  S.dbPrompt = false;
  renderSidebar();
}

async function dismissDefaultPrompt() {
  hideDefaultPrompt();
  await invoke('dismiss_default_browser_nag').catch(() => {});
}

/** Reflect the persisted snapshot without rebuilding the form (keeps focus and
 *  open select popups stable while changing settings). */
function syncSettingsUi() {
  const st = S.snap.settings;
  for (const btn of $$('#settings-sheet [data-action="set-font-size"]')) {
    const on = btn.dataset.value === st.font_size;
    btn.classList.toggle('on', on);
    btn.setAttribute('aria-pressed', on ? 'true' : 'false');
  }
  const eng = $('#set-engine');
  if (eng) eng.value = st.search_engine || 'bing';
  const hd = $('#set-history-days');
  if (hd) hd.value = String(st.history_days);
  const ab = $('#set-adblock');
  if (ab) ab.value = st.adblock_enabled === false ? '0' : '1';
  const dd = $('#set-download-dir');
  if (dd) {
    dd.textContent = st.download_dir || '';
    dd.title = st.download_dir || '';
  }
  const reset = $('#reset-download-dir');
  if (reset) reset.hidden = !st.download_dir_custom;
  const ask = $('#set-download-ask');
  if (ask) ask.value = st.download_ask ? '1' : '0';
}

function wlCardHtml() {
  const list = S.snap.settings.whitelist || [];
  return `<div class="b-card-title">白名单站点 <span class="extra">永不自动冷存</span></div>
    <div class="wl-chips">
      ${list.length ? list.map((d) => `<span class="wl-chip">${esc(d)}<button data-action="wl-remove" data-domain="${esc(d)}" title="移除">${ICONS.x}</button></span>`).join('') : '<span style="font-size:11.5px;color:var(--faint)">还没有白名单站点</span>'}
    </div>
    <div class="wl-add">
      <input id="wl-input" type="text" placeholder="例如 github.com，回车添加" value="${esc(S.wlDraft)}" spellcheck="false" autocomplete="off" />
      <button class="btn" data-action="wl-add">添加</button>
    </div>`;
}

async function updateSettings(patch) {
  const res = await runCmd('update_settings', { patch });
  if (!res) return;
  if (S.overlay === 'budget') renderBudget(true);
  else if (S.overlay === 'settings') syncSettingsUi();
}

async function addWhitelist() {
  const inp = $('#wl-input');
  const domain = (inp ? inp.value : S.wlDraft).trim();
  if (!domain) return;
  S.wlDraft = '';
  const res = await runCmd('add_whitelist', { domain });
  if (res && S.overlay === 'budget') {
    renderBudget(true);
    const again = $('#wl-input');
    if (again) again.focus();
  }
}

async function removeWhitelist(domain) {
  const res = await runCmd('remove_whitelist', { domain });
  if (res && S.overlay === 'budget') renderBudget(true);
}

/* --- in-app update ---
 * 检查由 UI 定时触发：启动后一次 + 每天 14:00 一次，静默进行。
 * 网络请求、下载与「重启后替换安装包」都在 Rust 侧完成
 * （Release 资产域名不带 CORS 头，页面里的 fetch 读不到）。
 */
const UPDATE_CHECK_HOUR = 14;
const UPDATE_RELEASES_URL = 'https://github.com/zhangjh/pinea-site/releases';

function updatePending() {
  const u = S.update;
  return !!u && (u.state === 'checking' || u.state === 'downloading');
}

function syncUpdateBadge() {
  const btn = $('#btn-settings');
  const u = S.update;
  const on = !!u && (u.state === 'downloading' || u.state === 'ready');
  if (btn) {
    btn.title = on && u.latest
      ? `设置 · 新版本 v${u.latest}${u.state === 'ready' ? ' 已就绪，重启后更新' : ' 正在下载'}`
      : '设置';
  }
  const dot = $('#update-dot');
  if (dot) dot.hidden = !on;
}

function setUpdateState(st) {
  S.update = st || null;
  syncUpdateBadge();
  if (S.overlay === 'settings') {
    const card = $('#s-about-card');
    if (card) card.innerHTML = aboutCardHtml();
  }
  if (st && st.state === 'ready' && !S.updateReadyToasted) {
    S.updateReadyToasted = true;
    toast('info', `新版本 v${st.latest} 已下载`, '打开设置点「重启并更新」即可完成升级。');
  }
}

async function checkForUpdate(manual) {
  if (updatePending()) return;
  try {
    const st = await invoke('update_check');
    if (st) setUpdateState(st);
  } catch (e) {
    // 静默检查失败不打扰：状态由 Rust 的 update-status 事件落到设置卡片里。
    if (manual) toast('error', '检查更新失败', String(e && e.message ? e.message : e));
  }
}

function nextUpdateCheckDelay() {
  const now = new Date();
  const next = new Date(now.getFullYear(), now.getMonth(), now.getDate(), UPDATE_CHECK_HOUR, 0, 0, 0);
  if (next <= now) next.setDate(next.getDate() + 1);
  return next.getTime() - now.getTime();
}

function scheduleDailyUpdateCheck() {
  setTimeout(async () => {
    await checkForUpdate(false);
    scheduleDailyUpdateCheck();
  }, nextUpdateCheckDelay());
}

const ABOUT_SITE_URL = 'https://pinea.zhangjh.cn';

function aboutQrHtml() {
  return [
    ['about-wechat.png', '微信公众号'],
    ['about-sponsor.png', '赞赏码'],
  ]
    .map(
      ([file, label]) => `<div class="qr-card">
        <img class="qr-img" src="/assets/${file}" alt="${label}" draggable="false" />
        <div class="qr-label">${label}</div>
      </div>`
    )
    .join('');
}

/** 关于卡片里的版本 / 更新状态行：按钮随更新状态切换。 */
function aboutVersionRow() {
  const u = S.update;
  const cur = (u && u.current) || (S.snap && S.snap.version) || '';
  const curText = cur ? `v${cur}` : '未知版本';
  const hint = `启动时与每天 ${UPDATE_CHECK_HOUR}:00 自动检查`;
  let sd = hint;
  let action = `<button class="btn" data-action="update-check">检查更新</button>`;
  let extra = '';
  if (u) {
    if (u.state === 'checking') {
      sd = '正在检查更新…';
      action = '';
    } else if (u.state === 'downloading') {
      const pct = Math.max(0, Math.min(100, u.progress || 0));
      sd = `正在后台下载 v${u.latest || ''}，完成后提示重启更新`;
      action = `<span class="sd">${pct}%</span>`;
      extra = `<div class="b-bar"><i style="width:${pct}%"></i></div>`;
    } else if (u.state === 'ready') {
      sd = `新版本 v${u.latest || ''} 已下载，重启后自动替换当前版本`;
      action = `<button class="btn primary" data-action="update-apply">重启并更新</button>`;
      extra = `<div class="b-note">${ICONS.info}<span>升级会重启应用；打开的标签、分组与历史都会保留。</span></div>`;
    } else if (u.state === 'error') {
      sd = `检查失败：${u.error || '暂时无法连接更新服务'}`;
      action = `<div class="b-row-actions"><button class="btn" data-action="update-releases">发布页</button><button class="btn" data-action="update-check">重试</button></div>`;
    } else {
      sd = `已是最新 · ${hint}`;
    }
  }
  return `<div class="b-set-row">
      <div><div class="sl">当前版本 ${esc(curText)}</div><div class="sd">${esc(sd)}</div></div>
      ${action}
    </div>${extra}`;
}

/** 引擎版本行：内核由系统提供，版本随系统 / 运行时更新，这里只做展示。 */
function aboutEngineRow() {
  const engine = S.snap && S.snap.engine;
  if (!engine) return '';
  return `<div class="b-set-row">
      <div><div class="sl">引擎</div><div class="sd">${esc(engine)}</div></div>
    </div>`;
}

function aboutCardHtml() {
  return `<div class="b-card-title">关于</div>
    <div class="about-head">
      <span class="about-logo">${ICONS.logo}</span>
      <div class="about-brand">
        <b>松针 Pinea</b>
        <span>轻量、AI 原生的桌面浏览器</span>
      </div>
    </div>
    <div class="b-set-row">
      <div><div class="sl">网站</div><div class="sd">pinea.zhangjh.cn</div></div>
      <button class="btn" data-action="about-site">打开</button>
    </div>
    ${aboutVersionRow()}
    ${aboutEngineRow()}
    <div class="about-qr-title">扫码支持</div>
    <div class="about-qr">${aboutQrHtml()}</div>`;
}

function applyUpdate() {
  const u = S.update;
  if (!u || u.state !== 'ready') return;
  confirmAction(
    '重启并更新',
    `松针将立即退出，替换为 v${u.latest} 后自动重启。未提交的页面输入会丢失，其余标签与历史保留。`,
    '立即更新',
    false,
    async () => {
      try {
        await invoke('update_apply');
      } catch (e) {
        toast('error', '更新失败', String(e && e.message ? e.message : e));
      }
    }
  );
}

/* --- downloads --- */
function fmtDlBytes(n) {
  n = Math.max(0, Number(n) || 0);
  if (n < 1024) return `${Math.round(n)} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v >= 100 ? Math.round(v) : v.toFixed(1)} ${units[i]}`;
}

function dlProgressText(p) {
  if (!p) return '准备中…';
  if (!p.received) return '等待数据…';
  const speed = p.speed > 0 ? ` · ${fmtDlBytes(p.speed)}/s` : '';
  return `${fmtDlBytes(p.received)}${speed}`;
}

function dlProgHtml(progress) {
  return `<div class="dl-prog"><div class="dl-bar"><i></i></div><span class="dl-prog-text">${esc(dlProgressText(progress))}</span></div>`;
}

const DL_STATE_LABEL = {
  downloading: '下载中',
  pausing: '暂停中',
  paused: '已暂停',
  canceled: '已停止',
  done: '已完成',
  failed: '失败',
};

/** 暂停 / 继续 / 停止目前仅 macOS 引擎支持。 */
function dlCanControl() {
  return !!S.snap && S.snap.platform === 'macos';
}

/** 下载记录可用的操作（下载面板行与进度 toast 共用）。 */
function dlActions(d) {
  if (!dlCanControl()) return [];
  if (d.state === 'downloading') {
    return [
      { id: 'pause-download', label: '暂停', dlid: d.id },
      { id: 'stop-download', label: '停止', dlid: d.id },
    ];
  }
  if (d.state === 'paused') {
    return [
      { id: 'resume-download', label: '继续', dlid: d.id },
      { id: 'stop-download', label: '停止', dlid: d.id },
    ];
  }
  return [];
}

function renderDownloads() {
  const s = S.snap;
  const list = s.downloads || [];
  const incognitoNote = inIncognito()
    ? '<div class="dl-note">无痕下载记录只保留在本次会话，关闭无痕工作区后清除；文件本身会留在磁盘上。</div>'
    : '';
  const rows = list.length
    ? list
        .map((d) => {
          const ico = d.state === 'done' ? ICONS.check : d.state === 'failed' ? ICONS.alert : ICONS.download;
          const label = DL_STATE_LABEL[d.state] || '下载中';
          const risk = d.risk
            ? `<div class="dl-risk ${d.risk}">${ICONS.alert}<span>${esc(d.risk_reason || '打开前请确认来源')}</span></div>`
            : '';
          const acts = dlActions(d);
          const actions =
            d.state === 'done' && d.path
              ? `<span class="dl-actions">
                  <button class="btn dl-act" data-action="open-download" data-path="${esc(d.path)}">打开文件</button>
                  <button class="btn dl-act" data-action="reveal-download" data-path="${esc(d.path)}">所在文件夹</button>
                </span>`
              : acts.length
                ? `<span class="dl-actions">${acts
                    .map(
                      (a) =>
                        `<button class="btn dl-act" data-action="${a.id}" data-dlid="${d.id}">${esc(a.label)}</button>`
                    )
                    .join('')}</span>`
                : '';
          const progress = d.state === 'downloading' ? dlProgHtml(S.dlProgress[d.id]) : '';
          return `<div class="dl-row" data-dlid="${d.id}">
            <span class="dl-ico ${d.state}">${ico}</span>
            <div class="dl-main">
              <div class="dl-name">${esc(d.filename)}</div>
              ${progress}
              <div class="dl-sub" title="${esc(d.path)}">${esc(d.path)}</div>
              ${risk}
            </div>
            ${actions}
            <span class="dl-state ${d.state}">${label}</span>
          </div>`;
        })
        .join('')
    : `<div class="modal-empty">还没有下载记录</div>`;
  overlayRoot.innerHTML = `<div class="overlay-backdrop" data-close-overlay></div>
    <div class="modal">
      <div class="modal-head">
        <span style="color:var(--pine);display:grid;place-items:center">${ICONS.download}</span>
        <h2>下载内容</h2>
        <span class="sub dl-head-dir" title="${esc(s.settings.download_dir || '')}">保存至 ${esc(s.settings.download_dir || '下载/Pinea')}</span>
        <button class="icon-btn" data-close-overlay title="关闭 (esc)">${ICONS.x}</button>
      </div>
      <div class="modal-body">${incognitoNote}${rows}</div>
    </div>`;
}

/* --- history --- */
let histSearchTimer = 0;

function historyDayLabel(ts) {
  const d = new Date(ts);
  const now = new Date();
  const startOf = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const diff = Math.round((startOf(now) - startOf(d)) / 86400000);
  if (diff <= 0) return '今天';
  if (diff === 1) return '昨天';
  if (diff < 7) return `${diff} 天前`;
  return `${d.getMonth() + 1} 月 ${d.getDate()} 日 周${'日一二三四五六'[d.getDay()]}`;
}

function historyTime(ts) {
  const d = new Date(ts);
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

async function openHistory() {
  if (inIncognito()) {
    toast('info', '无痕模式不显示历史', '普通历史不会在无痕工作区里出现。');
    return;
  }
  S.history = { query: '', items: [], total: 0, loading: true, seq: S.history.seq + 1 };
  await openOverlay('history');
  loadHistory(true);
}

async function loadHistory(reset) {
  const h = S.history;
  const seq = ++h.seq;
  h.loading = true;
  if (reset) {
    h.items = [];
    h.total = 0;
    if (S.overlay === 'history') renderHistory();
  }
  try {
    const page = await invoke('history_list', {
      query: h.query,
      offset: reset ? 0 : h.items.length,
      limit: 100,
    });
    if (seq !== h.seq) return;
    h.items = reset ? page.items : h.items.concat(page.items);
    h.total = page.total;
  } catch (e) {
    if (seq === h.seq) toast('error', '历史读取失败', String(e && e.message ? e.message : e));
  } finally {
    if (seq === h.seq) {
      h.loading = false;
      if (S.overlay === 'history') renderHistory();
    }
  }
}

function historyRowsHtml(items) {
  const groups = [];
  let cur = null;
  for (const it of items) {
    const label = historyDayLabel(it.visited_at);
    if (!cur || cur.label !== label) {
      cur = { label, items: [] };
      groups.push(cur);
    }
    cur.items.push(it);
  }
  return groups
    .map(
      (g) =>
        `<div class="hist-day">${esc(g.label)}</div>` +
        g.items
          .map(
            (it) => `<div class="hist-row" data-action="history-open" data-url="${esc(it.url)}" title="${esc(it.url)}">
          ${favWrap({ domain: it.domain, url: it.url })}
          <span class="hist-title">${esc(it.title || it.domain || it.url)}</span>
          <span class="hist-domain">${esc(it.domain)}</span>
          <span class="hist-time">${historyTime(it.visited_at)}</span>
          <button class="hist-del" data-action="history-del" data-id="${it.id}" title="删除这条记录">${ICONS.x}</button>
        </div>`
          )
          .join('')
    )
    .join('');
}

function bindHistoryScroll(body) {
  body.onscroll = () => {
    if (body.scrollTop + body.clientHeight >= body.scrollHeight - 40) {
      const h = S.history;
      if (!h.loading && h.items.length < h.total) loadHistory(false);
    }
  };
}

function renderHistory() {
  const h = S.history;
  const rowsHtml = h.items.length
    ? historyRowsHtml(h.items) +
      (h.items.length < h.total
        ? `<button class="hist-more" data-action="history-more">加载更多（${h.items.length} / ${h.total}）</button>`
        : '')
    : h.loading
      ? `<div class="modal-empty">正在读取历史…</div>`
      : `<div class="modal-empty">${h.query ? '没有匹配的历史记录。' : '还没有访问记录。<br/>打开网页后，浏览痕迹会按天归到这里。'}</div>`;

  const body = $('#hist-body');
  const shell = $('.hist-modal');
  if (shell && body) {
    body.innerHTML = rowsHtml;
    const cnt = $('.hist-count');
    if (cnt) cnt.textContent = `共 ${h.total} 条`;
    bindHistoryScroll(body);
    return;
  }

  overlayRoot.innerHTML = `<div class="overlay-backdrop" data-close-overlay></div>
    <div class="modal hist-modal">
      <div class="modal-head">
        <span style="color:var(--pine);display:grid;place-items:center">${ICONS.clock}</span>
        <h2>历史记录</h2>
        <span class="sub hist-count">共 ${h.total} 条</span>
        <button class="icon-btn" data-close-overlay title="关闭 (esc)">${ICONS.x}</button>
      </div>
      <div class="hist-search">
        ${ICONS.search}
        <input id="hist-input" type="text" placeholder="搜索标题或网址" value="${esc(h.query)}" spellcheck="false" autocomplete="off" />
        <button class="btn" data-action="history-clear">清空全部</button>
      </div>
      <div class="modal-body hist-body" id="hist-body">${rowsHtml}</div>
    </div>`;
  const inp = $('#hist-input');
  if (inp && document.activeElement !== inp) {
    inp.focus();
    inp.setSelectionRange(inp.value.length, inp.value.length);
  }
  const bd = $('#hist-body');
  if (bd) bindHistoryScroll(bd);
}

async function deleteHistory(id) {
  try {
    await invoke('history_delete', { ids: [id] });
  } catch (e) {
    toast('error', '删除失败', String(e && e.message ? e.message : e));
    return;
  }
  S.history.items = S.history.items.filter((x) => x.id !== id);
  S.history.total = Math.max(0, S.history.total - 1);
  renderHistory();
}

/* --- confirm --- */
function confirmAction(title, text, label, danger, onConfirm) {
  S.confirmData = { title, text, label, danger, onConfirm };
  openOverlay('confirm');
}

function confirmCloseIncognito() {
  confirmAction(
    '关闭无痕工作区',
    '无痕会话的全部标签、登录态、下载记录与权限决定将被销毁，且无法恢复。已下载的文件和已显式收藏的页面会保留。',
    '关闭并销毁',
    true,
    () => runCmd('close_incognito')
  );
}

function renderConfirm() {
  const c = S.confirmData;
  if (!c) return;
  overlayRoot.innerHTML = `<div class="overlay-backdrop" data-close-overlay></div>
    <div class="confirm">
      <h3>${esc(c.title)}</h3>
      <p>${esc(c.text)}</p>
      <div class="confirm-actions">
        <button class="btn" data-action="confirm-no">取消</button>
        <button class="btn ${c.danger ? 'danger' : 'primary'}" data-action="confirm-yes">${esc(c.label || '确定')}</button>
      </div>
    </div>`;
}

/* --- site permission prompt --- */
const PERM_LABEL = { camera: '摄像头', microphone: '麦克风', geolocation: '位置信息' };
const PERM_HINT = {
  camera: '页面将可以拍摄照片或视频。',
  microphone: '页面将可以录制声音。',
  geolocation: '页面将可以获取你当前的大致位置。',
};

function originLabel(origin) {
  return String(origin || '').replace(/^https?:\/\//, '');
}

function enqueuePermission(req) {
  if (!req || !req.token) return;
  S.permQueue.push(req);
  if (S.overlay === 'permission') {
    if (!S.permCurrent) showNextPermission();
    return;
  }
  showNextPermission();
}

function showNextPermission() {
  const req = S.permQueue[0] || null;
  S.permCurrent = req;
  if (!req) {
    if (S.overlay === 'permission') return closeOverlay();
    return;
  }
  openOverlay('permission');
}

async function answerPermission(allow) {
  const req = S.permCurrent || S.permQueue[0];
  if (!req) {
    if (S.overlay === 'permission') await closeOverlay();
    return;
  }
  S.permQueue = S.permQueue.filter((r) => r.token !== req.token);
  S.permCurrent = null;
  invoke('answer_permission', { token: req.token, allow: !!allow }).catch((e) =>
    toast('error', '权限设置失败', String(e && e.message ? e.message : e))
  );
  if (S.permQueue.length) {
    S.permCurrent = S.permQueue[0];
    renderOverlay();
  } else {
    await closeOverlay();
  }
}

function renderPermission() {
  const req = S.permCurrent;
  if (!req) return;
  const kind = PERM_LABEL[req.kind] ? req.kind : 'camera';
  const icon = kind === 'camera' ? ICONS.camera : kind === 'microphone' ? ICONS.mic : ICONS.location;
  const origin = originLabel(req.origin);
  overlayRoot.innerHTML = `<div class="overlay-backdrop" data-close-overlay></div>
    <div class="confirm perm-prompt" role="dialog" aria-modal="true">
      <div class="perm-head">
        <span class="perm-ico">${icon}</span>
        <div class="perm-copy">
          <h3>允许 ${esc(origin)} 使用${PERM_LABEL[kind]}？</h3>
          <p>${esc(PERM_HINT[kind])}${req.incognito ? '选择只记在本次无痕会话内，关闭后清除。' : '选择会被记住。'}</p>
        </div>
      </div>
      <div class="confirm-actions">
        <button class="btn" data-action="perm-deny">拒绝</button>
        <button class="btn primary" data-action="perm-allow">允许</button>
      </div>
    </div>`;
  const allow = overlayRoot.querySelector('[data-action="perm-allow"]');
  if (allow) allow.focus();
}

/* ------------------------------------------------------------------ */
/* Password vault (P1-6)                                               */
/* ------------------------------------------------------------------ */
const VAULT_AUTO_OPTIONS = [
  [5, '5 分钟'],
  [15, '15 分钟'],
  [30, '30 分钟'],
  [60, '60 分钟'],
  [0, '不自动锁定'],
];

function osUnlockName(backend, long = false) {
  if (backend === 'keychain') return long ? 'macOS 钥匙串（Touch ID / 系统密码）' : 'Touch ID / 系统密码';
  if (backend === 'dpapi') return long ? 'Windows Hello（DPAPI）' : 'Windows Hello';
  return '';
}

async function copyText(text) {
  const value = String(text ?? '');
  if (!value) return false;
  try {
    if (navigator.clipboard && navigator.clipboard.writeText) {
      await navigator.clipboard.writeText(value);
      return true;
    }
  } catch (e) {}
  try {
    const ta = document.createElement('textarea');
    ta.value = value;
    ta.setAttribute('readonly', '');
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    ta.style.left = '-9999px';
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand('copy');
    document.body.removeChild(ta);
    return ok;
  } catch (e) {
    return false;
  }
}

async function vaultCopy(text, label) {
  if (!text) return;
  const ok = await copyText(text);
  if (ok) toast('success', `已复制${label}`, '');
  else toast('warn', '复制失败', '请手动选择并复制');
}

function setVaultMsg(sel, msg) {
  const el = $(sel);
  if (!el) return;
  el.textContent = msg || '';
  el.classList.toggle('show', !!msg);
}

/* --- 设置页卡片 --- */
function vaultCardHtml() {
  const title = `<div class="b-card-title">密码与自动填充 <span class="extra">本机加密</span></div>`;
  if (inIncognito()) {
    return `${title}
      <div class="b-set-row">
        <div><div class="sl">无痕工作区不提供密码保险库</div><div class="sd">无痕标签页不会读取、保存或填充密码；退出无痕工作区后在普通窗口使用。</div></div>
      </div>`;
  }
  const st = S.vault.status;
  if (!st) {
    return `${title}
      <div class="b-set-row">
        <div><div class="sl">正在读取保险库状态</div><div class="sd">检查本机密码保险库</div></div>
      </div>`;
  }
  if (!st.available) {
    return `${title}
      <div class="b-set-row">
        <div><div class="sl">保险库不可用</div><div class="sd">无法访问本机应用数据目录，密码保险库暂时不可用。</div></div>
      </div>`;
  }
  const stateText = !st.initialized ? '尚未创建' : st.unlocked ? `已解锁 · ${st.entry_count} 条` : '已锁定';
  const stateDesc = !st.initialized
    ? '创建主密码后即可保存网站密码，并在登录表单旁一键填充'
    : st.unlocked
      ? '网站登录表单旁可一键填充；登录后会提示保存密码'
      : '解锁后可在标签页自动填充和保存密码';
  const osSupported = !!st.platform_os;
  const osDesc = !osSupported
    ? '当前平台不支持系统钥匙串免密解锁，仅使用主密码或恢复码'
    : st.os_unlock
      ? `已开启（${osUnlockName(st.platform_os, true)}）`
      : st.os_backend
        ? `未开启（${osUnlockName(st.platform_os, true)}）`
        : st.initialized
          ? '未开启：解锁后可绑定系统钥匙串 / Windows Hello'
          : `创建保险库时自动尝试绑定 ${osUnlockName(st.platform_os, true)}`;
  const canEnableOs = osSupported && !st.os_unlock && st.initialized && st.unlocked;
  return `${title}
    <div class="b-set-row">
      <div><div class="sl">密码保险库 · ${stateText}</div><div class="sd">${stateDesc}</div></div>
      <button class="btn primary" data-action="open-vault">${st.initialized && !st.unlocked ? '解锁' : '管理保险库'}</button>
    </div>
    <div class="b-set-row">
      <div><div class="sl">自动锁定</div><div class="sd">闲置超时或系统锁屏 / 休眠后自动锁定保险库</div></div>
      <select class="sel" id="set-vault-autolock">${VAULT_AUTO_OPTIONS.map(([v, l]) => `<option value="${v}" ${st.auto_lock_minutes === v ? 'selected' : ''}>${l}</option>`).join('')}</select>
    </div>
    <div class="b-set-row">
      <div><div class="sl">系统免密解锁</div><div class="sd">${esc(osDesc)}</div></div>
      ${st.os_unlock
        ? `<button class="btn" data-action="vault-os-disable">关闭</button>`
        : canEnableOs
          ? `<button class="btn" data-action="vault-os-enable">开启</button>`
          : ''}
    </div>
    <div class="b-note">${ICONS.info}<span>密码只保存在本机，逐条使用 XChaCha20-Poly1305 加密；主密码、恢复码与条目明文都不会离开设备；开启同步后只同步条目密文。</span></div>`;
}


/* --- WebDAV 同步（design.md §8） --- */
const SYNC_PRESETS = [
  ['jianguoyun', '坚果云（国内）', 'https://dav.jianguoyun.com/dav/'],
  ['nextcloud', 'Nextcloud / ownCloud', ''],
  ['koofr', 'Koofr', 'https://app.koofr.net/dav/Koofr'],
  ['custom', '自定义 WebDAV', ''],
];

let syncPollTimer = null;
let syncPollTicks = 0;

function syncDraftFromStatus(st) {
  const preset = (st && st.preset) || 'jianguoyun';
  const presetUrl = (SYNC_PRESETS.find(([k]) => k === preset) || [])[2] || '';
  return {
    preset,
    baseUrl: (st && st.base_url) || presetUrl,
    username: (st && st.username) || '',
    davPassword: '',
    masterPassword: '',
    recoveryCode: '',
    historyEnabled: !!(st && st.history_enabled),
    dirty: false,
  };
}

function syncEnsureDraft(st) {
  if (!S.sync.draft) S.sync.draft = syncDraftFromStatus(st);
  return S.sync.draft;
}

function syncCardHtml() {
  const title = `<div class="b-card-title">同步 <span class="extra">WebDAV · 端到端加密</span></div>`;
  if (inIncognito()) {
    return `${title}<div class="b-set-row"><div><div class="sl">无痕工作区不参与同步</div><div class="sd">无痕标签不会被同步；退出无痕工作区后在普通窗口管理同步。</div></div></div>`;
  }
  const st = S.sync.status;
  if (!st) {
    return `${title}<div class="b-set-row"><div><div class="sl">正在读取同步状态</div></div></div>`;
  }
  const d = syncEnsureDraft(st);
  const syncing = !!st.syncing;
  const disabled = S.sync.busy || syncing ? 'disabled' : '';
  const phase = st.sync_phase ? `正在${st.sync_phase}…` : '正在同步…';
  const last = st.last_sync_at ? new Date(st.last_sync_at).toLocaleString() : '尚未同步';
  const stateText = !st.configured
    ? '未配置'
    : syncing
      ? '同步中'
      : st.unlocked
        ? '已开启 · 变更自动推送'
        : st.auto_unlock
          ? '已配置 · 启动自动同步'
          : '已暂停 · 需主密码重新开启';
  const presetOpts = SYNC_PRESETS.map(
    ([key, label]) => `<option value="${key}" ${d.preset === key ? 'selected' : ''}>${label}</option>`
  ).join('');
  return `${title}
    <div class="b-set-row">
      <div><div class="sl">同步 · ${stateText}</div>
      <div class="sd">标签树、设置与密码保险库密文同步到你自己的 WebDAV 存储，上传前本地加密，云盘厂商看不见内容。不需要松针账号。本地变更自动推送；其他设备的改动在下次启动或点「立即同步」时拉取。</div></div>
    </div>
    <div class="b-set-row stack">
      <div><div class="sl">存储服务</div><div class="sd">坚果云需在网页端「账户信息 → 安全选项」生成第三方应用密码；Nextcloud 填你的服务器 DAV 地址；NAS 填挂载点目录（如 https://host/dav/挂载名/），不要填 /dav/ 根路径</div></div>
      <select class="sel" id="sync-preset" ${S.sync.busy ? 'disabled' : ''}>${presetOpts}</select>
      <input class="sel" id="sync-base-url" placeholder="WebDAV 地址" value="${esc(d.baseUrl)}" spellcheck="false" />
      <input class="sel" id="sync-username" placeholder="账号" value="${esc(d.username)}" spellcheck="false" autocomplete="off" />
      <input class="sel" id="sync-dav-password" type="password" placeholder="应用密码" value="${esc(d.davPassword)}" autocomplete="off" />
      ${st.unlocked ? '' : `<input class="sel" id="sync-master-password" type="password" placeholder="主密码（与保险库相同，首次设置/加入时填一次）" value="${esc(d.masterPassword)}" autocomplete="off" />
      <input class="sel" id="sync-recovery-code" placeholder="恢复码（可选，首次设置时填入可作第二恢复方式）" value="${esc(d.recoveryCode)}" spellcheck="false" autocomplete="off" />`}
    </div>
    <div class="b-set-row">
      <div><div class="sl">同步历史记录</div><div class="sd">默认关闭；开启后同步最近 90 天历史（同样加密）</div></div>
      <select class="sel" id="sync-history" ${S.sync.busy ? 'disabled' : ''}>
        <option value="0" ${!d.historyEnabled ? 'selected' : ''}>关闭</option>
        <option value="1" ${d.historyEnabled ? 'selected' : ''}>开启</option>
      </select>
    </div>
    <div class="b-set-row stack">
      <div><div class="sl">${syncing ? phase : '上次同步'}</div><div class="sd">${esc(last)}${st.pending_events ? ` · 待推送 ${st.pending_events} 条变更` : ''}${st.last_error ? ` · 上次失败：${esc(st.last_error)}` : ''}</div></div>
      <div class="sync-actions">
        <button class="btn" data-action="sync-test" ${disabled}>测试连接</button>
        <button class="btn primary" data-action="sync-configure" ${disabled}>${st.configured ? (st.unlocked ? '保存配置' : '保存并开启同步') : '开启同步'}</button>
        ${st.configured && !st.unlocked ? `<button class="btn" data-action="sync-unlock" ${disabled}>输主密码开启同步</button>` : ''}
        ${st.unlocked ? `<button class="btn" data-action="sync-now" ${disabled}>${syncing ? '同步中…' : '立即同步'}</button>
        <button class="btn" data-action="sync-lock" ${S.sync.busy ? 'disabled' : ''}>暂停同步</button>` : ''}
      </div>
    </div>
    ${S.sync.msg ? `<div class="b-note">${ICONS.info}<span>${esc(S.sync.msg)}</span></div>` : ''}
    <div class="b-note">${ICONS.info}<span>首次开启输一次主密码，此后同步密钥由系统钥匙串托管、启动自动同步；暂停同步会清除本机免密。主密码与恢复码全丢则同步数据不可恢复。</span></div>`;
}

/** 局部重绘同步卡片：保留正在编辑的输入框焦点与光标位置。 */
function renderSyncCard() {
  if (S.overlay !== 'settings') return;
  const card = $('#s-sync-card');
  if (!card) return;
  const active = card.contains(document.activeElement) ? document.activeElement : null;
  const keepId = active && active.id ? active.id : '';
  const start = active && typeof active.selectionStart === 'number' ? active.selectionStart : null;
  const end = active && typeof active.selectionEnd === 'number' ? active.selectionEnd : null;
  card.innerHTML = syncCardHtml();
  if (keepId) {
    const el = document.getElementById(keepId);
    if (el && !el.disabled) {
      el.focus();
      if (start !== null && typeof el.setSelectionRange === 'function') {
        try {
          el.setSelectionRange(start, end);
        } catch (e) {}
      }
    }
  }
}

function syncPollStop() {
  if (syncPollTimer) {
    clearInterval(syncPollTimer);
    syncPollTimer = null;
  }
}

/** 设置页打开期间轮询同步状态：同步进行中 0.7s 一次，空闲约 3.5s 一次。 */
function syncPollUpdate() {
  if (S.overlay !== 'settings') {
    syncPollStop();
    return;
  }
  if (syncPollTimer) return;
  syncPollTimer = setInterval(() => {
    if (S.overlay !== 'settings') {
      syncPollStop();
      return;
    }
    const fast = !!(S.sync.busy || (S.sync.status && S.sync.status.syncing));
    syncPollTicks += 1;
    if (fast || syncPollTicks % 5 === 0) refreshSyncStatus();
  }, 700);
}

async function refreshSyncStatus(force = false) {
  const prev = JSON.stringify(S.sync.status);
  try {
    S.sync.status = await invoke('sync_status');
  } catch (e) {
    S.sync.status = null;
  }
  const changed = JSON.stringify(S.sync.status) !== prev;
  if (S.sync.status && (!S.sync.draft || !S.sync.draft.dirty)) {
    S.sync.draft = syncDraftFromStatus(S.sync.status);
  }
  if (force || changed) renderSyncCard();
  syncPollUpdate();
  return S.sync.status;
}

function syncFormValues() {
  const d = S.sync.draft || syncDraftFromStatus(S.sync.status || {});
  const v = (id, key) => {
    const el = document.getElementById(id);
    return el ? el.value.trim() : String(d[key] || '').trim();
  };
  const historyEl = document.getElementById('sync-history');
  const historyVal = historyEl ? historyEl.value : d.historyEnabled ? '1' : '0';
  return {
    preset: v('sync-preset', 'preset') || 'custom',
    baseUrl: v('sync-base-url', 'baseUrl'),
    username: v('sync-username', 'username'),
    davPassword: v('sync-dav-password', 'davPassword'),
    masterPassword: v('sync-master-password', 'masterPassword'),
    recoveryCode: v('sync-recovery-code', 'recoveryCode') || null,
    historyEnabled: historyVal === '1',
  };
}

async function syncRun(fn, okMsg, opts = {}) {
  if (S.sync.busy) return;
  S.sync.busy = true;
  S.sync.msg = '';
  renderSyncCard();
  syncPollUpdate();
  try {
    const st = await fn();
    if (st) S.sync.status = st;
    if (opts.resetDraft) S.sync.draft = null;
    if (st && st.syncing) S.sync.msg = opts.syncingMsg || '同步正在进行中…';
    else S.sync.msg = okMsg || '';
  } catch (e) {
    S.sync.msg = String(e && e.message ? e.message : e);
  } finally {
    S.sync.busy = false;
    await refreshSyncStatus(true);
  }
}

async function refreshVaultStatus() {
  let st = null;
  try {
    st = await invoke('vault_status');
  } catch (e) {
    st = null;
  }
  applyVaultStatus(st);
  return st;
}

function applyVaultStatus(status) {
  S.vault.status = status || null;
  if (!status || !status.unlocked) {
    S.vault.entries = [];
    S.vault.totp = {};
    S.vault.totpFetching.clear();
    S.vault.totpFail = {};
    S.vault.draft = null;
    S.vault.showPass = false;
    S.vault.confirmDelete = null;
  }
  if (S.overlay === 'settings') {
    const card = $('#s-vault-card');
    if (card) card.innerHTML = vaultCardHtml();
  }
  if (S.overlay === 'vault') {
    if (!status || !status.unlocked || S.vault.view === 'list') renderVault();
    else {
      const sub = $('#vault-sub');
      if (sub) sub.textContent = vaultSubLabel();
    }
  }
}

function vaultSubLabel() {
  const st = S.vault.status;
  if (!st) return '正在读取…';
  if (!st.available) return '不可用';
  if (!st.initialized) return '尚未创建';
  if (!st.unlocked) return '已锁定';
  return `已解锁 · ${S.vault.entries.length || st.entry_count || 0} 条`;
}

function resetVaultUi() {
  stopVaultTimer();
  const v = S.vault;
  v.entries = [];
  v.totp = {};
  v.totpFetching.clear();
  v.totpFail = {};
  v.view = 'list';
  v.query = '';
  v.draft = null;
  v.showPass = false;
  v.confirmDelete = null;
  v.gen.value = '';
  v.genReturn = 'list';
  v.authMode = 'password';
  v.retryUntil = 0;
  v.pendingFill = false;
  v.unlockHost = '';
  v.recoveryCode = '';
  v.recoveryTitle = '';
  v.confirmRegen = false;
  v.importFile = null;
  v.importResult = null;
  v.exportPath = '';
  v.busy = false;
  v.pendingSave = null;
}

async function loadVaultEntries() {
  let list = [];
  try {
    list = await invoke('vault_list');
  } catch (e) {
    list = [];
  }
  S.vault.entries = Array.isArray(list) ? list : [];
  S.vault.totp = {};
  S.vault.totpFetching.clear();
  S.vault.totpFail = {};
}

async function openVaultOverlay() {
  if (inIncognito()) {
    toast('info', '无痕工作区不提供密码保险库', '退出无痕工作区后再使用密码保险库。');
    return;
  }
  resetVaultUi();
  const st = await refreshVaultStatus();
  if (st && st.unlocked) await loadVaultEntries();
  await openOverlay('vault');
  setVaultRetry(st && st.retry_after_secs ? st.retry_after_secs : 0);
}

/* --- 渲染 --- */
function renderVault() {
  const v = S.vault;
  const st = v.status;
  const active = overlayRoot.contains(document.activeElement) ? document.activeElement : null;
  const activeId = active && active.id ? active.id : '';
  let body = '';
  if (inIncognito()) body = vaultIncognitoHtml();
  else if (!st) body = `<div class="vault-auth"><div class="vault-loading">正在读取保险库状态…</div></div>`;
  else if (!st.available) body = vaultUnavailableHtml();
  else if (v.recoveryCode) body = vaultRecoveryHtml();
  else if (!st.initialized) body = vaultSetupHtml();
  else if (!st.unlocked) body = vaultUnlockHtml();
  else if (v.view === 'form') body = vaultFormHtml();
  else if (v.view === 'generator') body = vaultGeneratorHtml();
  else if (v.view === 'security') body = vaultSecurityHtml();
  else if (v.view === 'transfer') body = vaultTransferHtml();
  else body = vaultListHtml();

  const closable = !v.recoveryCode;
  overlayRoot.innerHTML = `<div class="overlay-backdrop" ${closable ? 'data-close-overlay' : ''}></div>
    <aside class="sheet vault-sheet" id="vault-sheet">
      <div class="sheet-head">
        <h2>密码保险库</h2>
        <span class="sub" id="vault-sub">${esc(vaultSubLabel())}</span>
        ${st && st.unlocked && closable ? `<button class="icon-btn" data-action="vault-lock" title="立即锁定">${ICONS.lock}</button>` : ''}
        ${closable ? `<button class="icon-btn" data-close-overlay title="关闭 (esc)">${ICONS.x}</button>` : ''}
      </div>
      <div class="sheet-body vault-body" id="vault-body">${body}</div>
    </aside>`;

  ensureVaultTimer();
  if (activeId) {
    const el = document.getElementById(activeId);
    if (el && !el.disabled) {
      el.focus();
      if (typeof el.value === 'string' && el.setSelectionRange && el.type !== 'range') {
        try {
          el.setSelectionRange(el.value.length, el.value.length);
        } catch (e) {}
      }
    }
  } else {
    focusVaultPrimary();
  }
  if (st && st.unlocked && !v.recoveryCode && v.view === 'list') refreshVaultTotp();
}

function focusVaultPrimary() {
  const v = S.vault;
  const st = v.status;
  if (!st) return;
  let el = null;
  if (v.recoveryCode) el = overlayRoot.querySelector('[data-action="vault-recovery-ack"]');
  else if (!st.initialized) el = $('#vault-setup-pass');
  else if (!st.unlocked) el = v.authMode === 'recovery' ? $('#vault-unlock-code') : $('#vault-unlock-pass');
  else if (v.view === 'form') el = $('#vf-domain');
  else if (v.view === 'list') el = $('#vault-search');
  if (el && !el.disabled) el.focus();
}

function setVaultBusy(b) {
  S.vault.busy = !!b;
  if (b) {
    for (const el of $$('#vault-body .btn, #vault-body input, #vault-body textarea, #vault-body select')) {
      if (el.disabled) continue;
      el.setAttribute('data-vault-busy', '1');
      el.disabled = true;
    }
  } else {
    for (const el of $$('#vault-body [data-vault-busy]')) {
      el.disabled = false;
      el.removeAttribute('data-vault-busy');
    }
  }
}

function vaultIncognitoHtml() {
  return `<div class="vault-auth">
    <div class="vault-auth-ico">${ICONS.lock}</div>
    <h3>无痕工作区不提供密码保险库</h3>
    <p class="vault-auth-sub">无痕标签页不会读取、保存或填充密码，也不会与保险库通信。请退出无痕工作区后在普通窗口使用。</p>
  </div>`;
}

function vaultUnavailableHtml() {
  return `<div class="vault-auth">
    <div class="vault-auth-ico danger">${ICONS.alert}</div>
    <h3>保险库不可用</h3>
    <p class="vault-auth-sub">无法读取或写入本机应用数据目录，密码保险库暂时不可用。请检查磁盘权限或空间后重启松针。</p>
  </div>`;
}

function vaultSetupHtml() {
  return `<div class="vault-auth">
    <div class="vault-auth-ico">${ICONS.key}</div>
    <h3>创建密码保险库</h3>
    <p class="vault-auth-sub">密码只保存在本机，逐条加密。忘记主密码时只能用一次性恢复码找回，请先设置一个足够强的主密码。</p>
    <input class="sel vault-input" id="vault-setup-pass" type="password" placeholder="设置主密码（至少 8 个字符）" autocomplete="new-password" spellcheck="false">
    <input class="sel vault-input" id="vault-setup-pass2" type="password" placeholder="再输入一次主密码" data-enter="vault-setup" autocomplete="new-password" spellcheck="false">
    <button class="btn primary vault-submit" data-action="vault-setup">创建保险库</button>
    <div class="vault-msg" id="vault-setup-msg"></div>
    <div class="vault-note">创建后会展示一次性恢复码；无痕工作区不可使用保险库。</div>
  </div>`;
}

function vaultUnlockHtml() {
  const st = S.vault.status || {};
  const v = S.vault;
  const retryLeft = v.retryUntil > Date.now() ? Math.ceil((v.retryUntil - Date.now()) / 1000) : 0;
  const blocked = retryLeft > 0;
  const osName = osUnlockName(st.platform_os);
  return `<div class="vault-auth">
    <div class="vault-auth-ico">${ICONS.lock}</div>
    <h3>解锁密码保险库</h3>
    <p class="vault-auth-sub">保险库已锁定。解锁后可在登录表单旁自动填充，并在登录后保存密码。</p>
    ${st.os_unlock && osName
      ? `<button class="btn vault-os-btn" data-action="vault-unlock-os"><span class="vault-os-ico">${st.platform_os === 'dpapi' ? ICONS.key : ICONS.lock}</span>使用 ${esc(osName)} 解锁</button>
         <div class="vault-or"><span>或使用保险库密码</span></div>`
      : ''}
    <div class="vault-tabs" role="tablist">
      <button class="vault-tab ${v.authMode === 'password' ? 'on' : ''}" data-action="vault-auth-tab" data-mode="password" role="tab">主密码</button>
      <button class="vault-tab ${v.authMode === 'recovery' ? 'on' : ''}" data-action="vault-auth-tab" data-mode="recovery" role="tab">恢复码</button>
    </div>
    ${v.authMode === 'recovery'
      ? `<input class="sel vault-input" id="vault-unlock-code" type="text" placeholder="XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX" data-enter="vault-unlock-recovery" spellcheck="false" autocomplete="off">
         <button class="btn primary vault-submit" data-action="vault-unlock-recovery" ${blocked ? 'disabled' : ''}>用恢复码解锁</button>`
      : `<input class="sel vault-input" id="vault-unlock-pass" type="password" placeholder="输入主密码" data-enter="vault-unlock" autocomplete="current-password" spellcheck="false">
         <button class="btn primary vault-submit" data-action="vault-unlock" ${blocked ? 'disabled' : ''}>解锁</button>`}
    <div class="vault-retry" id="vault-retry">${blocked ? `尝试次数过多，请 ${retryLeft} 秒后再试` : ''}</div>
    <div class="vault-msg" id="vault-auth-msg"></div>
  </div>`;
}

function vaultRecoveryHtml() {
  const v = S.vault;
  return `<div class="vault-auth vault-recovery">
    <div class="vault-auth-ico">${ICONS.key}</div>
    <h3>${esc(v.recoveryTitle || '请保存你的恢复码')}</h3>
    <p class="vault-auth-sub">这是你唯一的一次性恢复码，忘记主密码时用它解锁保险库。请抄写或存入离线密码管理器，不要截图或保存在本机。</p>
    <div class="vault-code" id="vault-recovery-code">${esc(v.recoveryCode)}</div>
    <div class="vault-recovery-actions">
      <button class="btn" data-action="vault-copy-recovery">${ICONS.copy}复制恢复码</button>
      <button class="btn primary" data-action="vault-recovery-ack">我已妥善保存</button>
    </div>
  </div>`;
}

function vaultListHtml() {
  const v = S.vault;
  return `<div class="vault-toolbar">
      <div class="vault-search">${ICONS.search}<input id="vault-search" type="text" placeholder="搜索站点、用户名或备注" value="${esc(v.query)}" spellcheck="false" autocomplete="off"></div>
      <button class="btn primary" data-action="vault-new">${ICONS.plus}新增</button>
    </div>
    <div class="vault-links">
      <button class="vault-link" data-action="vault-fill">${ICONS.pin}<span>填充当前页面</span></button>
      <button class="vault-link" data-action="vault-view-generator">${ICONS.key}<span>生成密码</span></button>
      <button class="vault-link" data-action="vault-view-transfer">${ICONS.download}<span>导入 / 导出</span></button>
      <button class="vault-link" data-action="vault-view-security">${ICONS.lock}<span>安全设置</span></button>
    </div>
    <div class="vault-list" id="vault-list">${vaultListItemsHtml()}</div>`;
}

function vaultListItemsHtml() {
  const v = S.vault;
  if (!v.entries.length) {
    return `<div class="vault-empty">${ICONS.key}<div>还没有保存的密码</div><span>登录网站后可在提示中保存，也可以点「新增」手动添加。</span></div>`;
  }
  const q = (v.query || '').trim().toLowerCase();
  const items = v.entries.filter((e) => {
    if (!q) return true;
    return [e.title, e.domain, e.username, e.notes, e.url].some((x) => String(x || '').toLowerCase().includes(q));
  });
  if (!items.length) {
    return `<div class="vault-empty"><div>没有匹配「${esc(v.query.trim())}」的条目</div></div>`;
  }
  return items.map(vaultRowHtml).join('');
}

function vaultRowHtml(e) {
  const v = S.vault;
  const confirming = v.confirmDelete === e.id;
  const host = e.domain || hostOf(e.url) || '?';
  const letter = (host.replace(/^www\./, '')[0] || '?').toUpperCase();
  const hue = [...host].reduce((a, c) => (a * 31 + c.charCodeAt(0)) % 360, 7);
  const hasTotp = !!e.has_totp;
  return `<div class="vault-row ${confirming ? 'confirming' : ''}" data-vault-row="${esc(e.id)}">
    <span class="vault-avatar" style="--h:${hue}">${esc(letter)}</span>
    <div class="vault-row-main">
      <div class="vault-row-title">${esc(e.title || e.domain)}</div>
      <div class="vault-row-sub">${esc(e.domain)}${e.username ? ` · ${esc(e.username)}` : ''}</div>
    </div>
    ${hasTotp ? `<button class="vault-totp" data-action="vault-copy-totp" data-id="${esc(e.id)}" data-totp-id="${esc(e.id)}" title="复制两步验证码"><b>······</b><span></span></button>` : ''}
    <div class="vault-row-actions">
      ${confirming
        ? `<button class="btn sm danger" data-action="vault-delete-confirm" data-id="${esc(e.id)}">删除</button><button class="btn sm" data-action="vault-delete-cancel">取消</button>`
        : `<button class="icon-btn" data-action="vault-copy-user" data-id="${esc(e.id)}" title="复制用户名">${ICONS.doc}</button>
           <button class="icon-btn" data-action="vault-copy-pass" data-id="${esc(e.id)}" title="复制密码">${ICONS.key}</button>
           <button class="icon-btn" data-action="vault-edit" data-id="${esc(e.id)}" title="编辑">${ICONS.edit}</button>
           <button class="icon-btn" data-action="vault-delete" data-id="${esc(e.id)}" title="删除">${ICONS.trash}</button>`}
    </div>
  </div>`;
}

function vaultFormHtml() {
  const d = S.vault.draft || {};
  const editing = !!d.id;
  return `<div class="vault-subhead"><button class="vault-back" data-action="vault-back">${ICONS.back}返回</button><h3>${editing ? '编辑条目' : '新增条目'}</h3></div>
  <div class="vault-card vault-form">
    <label class="vault-field"><span>站点域名</span><input class="sel vault-input" id="vf-domain" data-vault-field="domain" value="${esc(d.domain)}" placeholder="example.com" spellcheck="false" autocomplete="off"></label>
    <label class="vault-field"><span>登录地址（可选）</span><input class="sel vault-input" id="vf-url" data-vault-field="url" value="${esc(d.url)}" placeholder="https://example.com/login" spellcheck="false" autocomplete="off"></label>
    <label class="vault-field"><span>名称（可选）</span><input class="sel vault-input" id="vf-title" data-vault-field="title" value="${esc(d.title)}" placeholder="默认使用域名" autocomplete="off"></label>
    <label class="vault-field"><span>用户名</span><input class="sel vault-input" id="vf-user" data-vault-field="username" value="${esc(d.username)}" placeholder="邮箱或用户名" spellcheck="false" autocomplete="off"></label>
    <div class="vault-field"><span>密码</span>
      <div class="vault-pass-row">
        <input class="sel vault-input" id="vf-pass" data-vault-field="password" type="${S.vault.showPass ? 'text' : 'password'}" value="${esc(d.password)}" autocomplete="off" spellcheck="false">
        <button class="icon-btn" data-action="vault-toggle-pass" title="显示 / 隐藏密码">${S.vault.showPass ? ICONS.eyeOff : ICONS.eye}</button>
        <button class="btn" data-action="vault-generate">生成</button>
      </div>
    </div>
    <label class="vault-field"><span>两步验证（TOTP，可选）</span><input class="sel vault-input" id="vf-totp" data-vault-field="totp" value="${esc(d.totp)}" placeholder="otpauth://totp/... 或 Base32 密钥" spellcheck="false" autocomplete="off"></label>
    <label class="vault-field"><span>备注（可选）</span><textarea class="sel vault-textarea" id="vf-notes" data-vault-field="notes" rows="2" spellcheck="false">${esc(d.notes)}</textarea></label>
    <div class="vault-form-actions">
      <button class="btn" data-action="vault-back">取消</button>
      <button class="btn primary" data-action="vault-save">保存</button>
    </div>
    <div class="vault-form-hint">同站点、同用户名的条目会更新而不是重复保存。密码与 TOTP 密钥在磁盘上逐条加密。</div>
  </div>`;
}

function vaultGeneratorHtml() {
  const g = S.vault.gen;
  const fromForm = S.vault.genReturn === 'form';
  return `<div class="vault-subhead"><button class="vault-back" data-action="vault-back">${ICONS.back}返回</button><h3>生成强密码</h3></div>
  <div class="vault-card vault-gen">
    <div class="vault-gen-value-row">
      <input class="sel vault-gen-value" id="vault-gen-value" type="text" readonly value="${esc(g.value)}" spellcheck="false">
      <button class="icon-btn" data-action="vault-gen-copy" title="复制密码">${ICONS.copy}</button>
    </div>
    <div class="vault-gen-row">
      <span class="vault-gen-label">长度</span>
      <input type="range" id="vault-gen-length" min="8" max="64" step="1" value="${g.length}">
      <span class="vault-gen-len" id="vault-gen-len">${g.length}</span>
    </div>
    <div class="vault-gen-opts">
      ${[['upper', 'A-Z 大写'], ['lower', 'a-z 小写'], ['digits', '0-9 数字'], ['symbols', '!#$ 符号']].map(([k, label]) => `<label class="vault-check"><input type="checkbox" data-gen-opt="${k}" ${g[k] ? 'checked' : ''}><span>${label}</span></label>`).join('')}
    </div>
    <div class="vault-form-actions">
      <button class="btn" data-action="vault-gen-regen">${ICONS.reload}重新生成</button>
      ${fromForm ? `<button class="btn primary" data-action="vault-gen-use">使用此密码</button>` : ''}
    </div>
  </div>`;
}

function vaultSecurityHtml() {
  const st = S.vault.status || {};
  const v = S.vault;
  const osSupported = !!st.platform_os;
  const osName = osUnlockName(st.platform_os, true);
  return `<div class="vault-subhead"><button class="vault-back" data-action="vault-back">${ICONS.back}返回</button><h3>安全设置</h3></div>
  <div class="vault-card">
    <div class="vault-card-title">修改主密码</div>
    <div class="vault-card-sub">只重新包裹保险库密钥，不改动已保存的条目；恢复码继续有效。</div>
    <input class="sel vault-input" id="vs-old" type="password" placeholder="当前主密码" autocomplete="current-password">
    <input class="sel vault-input" id="vs-new" type="password" placeholder="新主密码（至少 8 个字符）" autocomplete="new-password">
    <input class="sel vault-input" id="vs-new2" type="password" placeholder="再输入一次新主密码" data-enter="vault-change-password" autocomplete="new-password">
    <button class="btn primary" data-action="vault-change-password">修改主密码</button>
    <div class="vault-msg" id="vs-msg"></div>
  </div>
  <div class="vault-card">
    <div class="vault-card-title">恢复码</div>
    <div class="vault-card-sub">${st.has_recovery ? '重新生成后旧恢复码立即失效；新恢复码只展示一次。' : '尚未生成恢复码。'}</div>
    ${v.confirmRegen
      ? `<div class="vault-confirm-row"><span>旧恢复码将立即失效，确定重新生成？</span><button class="btn" data-action="vault-regen-cancel">取消</button><button class="btn danger" data-action="vault-regen-recovery">确定重新生成</button></div>`
      : `<button class="btn" data-action="vault-regen-recovery">重新生成恢复码</button>`}
  </div>
  <div class="vault-card">
    <div class="vault-card-title">系统免密解锁</div>
    <div class="vault-card-sub">${osSupported
      ? st.os_unlock
        ? `已开启：${esc(osName)}。解锁时只需通过系统验证，验证失败仍可输入主密码。`
        : `未开启。开启后可用 ${esc(osName)} 解锁，无需每次输入主密码。`
      : '当前平台不支持系统钥匙串免密解锁，仅能使用主密码或恢复码解锁。'}</div>
    ${osSupported
      ? st.os_unlock
        ? `<button class="btn" data-action="vault-os-disable">关闭系统免密解锁</button>`
        : `<button class="btn" data-action="vault-os-enable">开启系统免密解锁</button>`
      : ''}
  </div>`;
}

function vaultTransferHtml() {
  const v = S.vault;
  const imp = v.importFile;
  const r = v.importResult;
  return `<div class="vault-subhead"><button class="vault-back" data-action="vault-back">${ICONS.back}返回</button><h3>导入与导出</h3></div>
  <div class="vault-card">
    <div class="vault-card-title">导入密码</div>
    <div class="vault-card-sub">支持 Chrome、Bitwarden、1Password 导出的 CSV，Bitwarden 未加密 JSON，以及松针加密备份。同站点、同用户名的条目会被更新。</div>
    ${imp
      ? `<div class="vault-file-row"><span class="vault-file-name">${esc(imp.name)}${imp.encrypted ? ' · 加密备份' : ''}</span><button class="btn" data-action="vault-import-clear">清除</button></div>
         ${imp.encrypted ? `<input class="sel vault-input" id="vault-import-pass" type="password" placeholder="输入备份口令" data-enter="vault-import-start" autocomplete="off" spellcheck="false">` : ''}
         <button class="btn primary" data-action="vault-import-start">开始导入</button>`
      : `<label class="btn vault-file-btn" for="vault-import-file">${ICONS.doc}选择导出文件</label>
         <input type="file" id="vault-import-file" accept=".csv,.json,text/csv,application/json" hidden>`}
    <div class="vault-msg" id="vault-import-msg"></div>
    ${r
      ? `<div class="vault-import-result">来源：${esc(r.source || '未知')}；新增 ${r.imported || 0} 条，更新 ${r.updated || 0} 条${r.skipped ? `，跳过 ${r.skipped} 条` : ''}。${r.warnings && r.warnings.length ? `<div class="vault-warn-list">${r.warnings.slice(0, 3).map((x) => `<div>${esc(x)}</div>`).join('')}</div>` : ''}</div>`
      : ''}
  </div>
  <div class="vault-card">
    <div class="vault-card-title">导出加密备份</div>
    <div class="vault-card-sub">导出为口令加密的 JSON 文件（Argon2id + XChaCha20-Poly1305），保存到下载目录；忘记口令无法恢复。</div>
    ${v.exportPath ? `<div class="vault-export-done"><span>已导出：<code>${esc(v.exportPath)}</code></span><button class="btn" data-action="vault-copy-export-path">复制路径</button></div>` : ''}
    <input class="sel vault-input" id="vault-export-pass" type="password" placeholder="设置备份口令（至少 8 个字符）" autocomplete="new-password" spellcheck="false">
    <input class="sel vault-input" id="vault-export-pass2" type="password" placeholder="再输入一次备份口令" data-enter="vault-export" autocomplete="new-password" spellcheck="false">
    <button class="btn primary" data-action="vault-export">导出加密备份</button>
    <div class="vault-msg" id="vault-export-msg"></div>
  </div>`;
}

/* --- 解锁 / 首次设置 / 锁定 --- */
function setVaultRetry(secs) {
  const s = Number(secs) || 0;
  S.vault.retryUntil = s > 0 ? Date.now() + s * 1000 : 0;
  syncVaultRetryUi();
  ensureVaultTimer();
}

function syncVaultRetryUi() {
  const left = S.vault.retryUntil ? Math.max(0, Math.ceil((S.vault.retryUntil - Date.now()) / 1000)) : 0;
  const el = $('#vault-retry');
  if (el) el.textContent = left > 0 ? `尝试次数过多，请 ${left} 秒后再试` : '';
  for (const btn of $$('#vault-body [data-action="vault-unlock"], #vault-body [data-action="vault-unlock-recovery"]')) {
    btn.disabled = left > 0 || S.vault.busy;
  }
}

async function vaultSetup() {
  if (S.vault.busy) return;
  const p1 = ($('#vault-setup-pass') || {}).value || '';
  const p2 = ($('#vault-setup-pass2') || {}).value || '';
  if (p1.length < 8) return setVaultMsg('#vault-setup-msg', '主密码至少 8 个字符');
  if (p1 !== p2) return setVaultMsg('#vault-setup-msg', '两次输入的主密码不一致');
  setVaultMsg('#vault-setup-msg', '');
  setVaultBusy(true);
  try {
    const res = await invoke('vault_setup', { password: p1 });
    S.vault.status = (res && res.status) || S.vault.status;
    S.vault.recoveryCode = (res && res.recoveryCode) || '';
    S.vault.recoveryTitle = '请保存你的恢复码';
    S.vault.view = 'list';
    renderVault();
    toast('success', '密码保险库已创建', '请立即抄写或离线保存一次性恢复码');
  } catch (e) {
    setVaultMsg('#vault-setup-msg', String(e && e.message ? e.message : e));
  } finally {
    setVaultBusy(false);
  }
}

async function vaultUnlock(mode) {
  if (S.vault.busy) return;
  if (S.vault.retryUntil > Date.now()) {
    syncVaultRetryUi();
    return;
  }
  const input = mode === 'recovery' ? $('#vault-unlock-code') : $('#vault-unlock-pass');
  const value = input ? input.value : '';
  if (mode === 'recovery' && !value.trim()) return setVaultMsg('#vault-auth-msg', '请输入恢复码');
  if (mode === 'password' && !value) return setVaultMsg('#vault-auth-msg', '请输入主密码');
  setVaultMsg('#vault-auth-msg', '');
  S.vault.busy = true;
  syncVaultRetryUi();
  try {
    const st = mode === 'recovery' ? await invoke('vault_unlock_recovery', { code: value }) : await invoke('vault_unlock', { password: value });
    await finishVaultUnlock(st);
  } catch (e) {
    setVaultMsg('#vault-auth-msg', String(e && e.message ? e.message : e));
    let st = null;
    try {
      st = await invoke('vault_status');
    } catch (err) {}
    if (st) {
      S.vault.status = st;
      setVaultRetry(st.retry_after_secs || 0);
    }
  } finally {
    S.vault.busy = false;
    syncVaultRetryUi();
  }
}

async function vaultUnlockOs() {
  if (S.vault.busy) return;
  setVaultMsg('#vault-auth-msg', '');
  setVaultBusy(true);
  try {
    const st = await invoke('vault_unlock_os');
    await finishVaultUnlock(st);
  } catch (e) {
    setVaultMsg('#vault-auth-msg', String(e && e.message ? e.message : e));
  } finally {
    setVaultBusy(false);
    syncVaultRetryUi();
  }
}

async function finishVaultUnlock(st) {
  S.vault.status = st || S.vault.status;
  S.vault.retryUntil = 0;
  S.vault.authMode = 'password';
  await loadVaultEntries();
  if (S.vault.pendingSave) {
    const token = S.vault.pendingSave;
    S.vault.pendingSave = null;
    S.vault.pendingFill = false;
    S.vault.unlockHost = '';
    if (S.overlay) await closeOverlay();
    try {
      await invoke('vault_save_prompt_answer', { token, action: 'save' });
    } catch (e) {
      toast('error', '保存失败', String(e && e.message ? e.message : e));
    }
    return;
  }
  if (S.vault.pendingFill) {
    S.vault.pendingFill = false;
    S.vault.unlockHost = '';
    await closeOverlay();
    await vaultFillActive();
    return;
  }
  if (S.overlay === 'vault') {
    S.vault.view = 'list';
    renderVault();
  } else if (S.overlay === 'settings') {
    const card = $('#s-vault-card');
    if (card) card.innerHTML = vaultCardHtml();
  } else if (S.vault.status && S.vault.status.unlocked) {
    await openOverlay('vault');
  }
}

async function vaultLock() {
  try {
    const st = await invoke('vault_lock');
    S.vault.retryUntil = 0;
    S.vault.pendingFill = false;
    S.vault.pendingSave = null;
    applyVaultStatus(st || { available: true, initialized: true, unlocked: false });
    toast('info', '密码保险库已锁定', '解锁后才能自动填充和保存密码');
  } catch (e) {
    toast('error', '锁定失败', String(e && e.message ? e.message : e));
  }
}

async function vaultFillActive() {
  const res = await closeOverlayThen(() => invoke('vault_fill_active'));
  if (!res) return;
  if ((res.count || 0) > 0) toast('success', '已填充当前页面', `已填入 ${res.count} 个字段`);
  else toast('info', '未找到可填充的表单', '当前页面没有识别到登录输入框，或没有匹配该站点的条目。');
}

/* --- 条目 CRUD --- */
function syncDraftFromForm() {
  const d = S.vault.draft;
  if (!d) return;
  for (const el of $$('#vault-body [data-vault-field]')) d[el.dataset.vaultField] = el.value;
}

function vaultNewEntry() {
  S.vault.draft = { id: '', domain: '', url: '', title: '', username: '', password: '', totp: '', notes: '' };
  S.vault.showPass = false;
  S.vault.view = 'form';
  renderVault();
}

function vaultEditEntry(id) {
  const e = S.vault.entries.find((x) => x.id === id);
  if (!e) return;
  S.vault.draft = {
    id: e.id,
    domain: e.domain || '',
    url: e.url || '',
    title: e.title || '',
    username: e.username || '',
    password: e.password || '',
    totp: e.totp || '',
    notes: e.notes || '',
  };
  S.vault.showPass = false;
  S.vault.view = 'form';
  renderVault();
}

async function vaultSaveForm() {
  const d = S.vault.draft;
  if (!d || S.vault.busy) return;
  syncDraftFromForm();
  if (!(d.domain || '').trim()) {
    toast('warn', '请填写站点域名', '例如 github.com');
    const el = $('#vf-domain');
    if (el) el.focus();
    return;
  }
  if (!d.password && !(d.totp || '').trim()) {
    toast('warn', '请填写密码', '密码与 TOTP 密钥至少填一项');
    const el = $('#vf-pass');
    if (el) el.focus();
    return;
  }
  setVaultBusy(true);
  try {
    const payload = {
      id: d.id || null,
      domain: d.domain.trim(),
      url: (d.url || '').trim(),
      title: (d.title || '').trim(),
      username: (d.username || '').trim(),
      password: d.password || '',
      totp: (d.totp || '').trim(),
      notes: d.notes || '',
    };
    const editing = !!d.id;
    await invoke('vault_save_entry', { entry: payload });
    S.vault.draft = null;
    S.vault.view = 'list';
    await loadVaultEntries();
    let st = null;
    try {
      st = await invoke('vault_status');
    } catch (e) {}
    if (st) S.vault.status = st;
    if (S.overlay === 'vault') renderVault();
    toast('success', editing ? '已更新条目' : '已保存条目', `${payload.domain}${payload.username ? ' · ' + payload.username : ''}`);
  } catch (e) {
    toast('error', '保存失败', String(e && e.message ? e.message : e));
  } finally {
    setVaultBusy(false);
  }
}

async function vaultDeleteEntry(id) {
  try {
    await invoke('vault_delete_entry', { id });
    S.vault.confirmDelete = null;
    await loadVaultEntries();
    let st = null;
    try {
      st = await invoke('vault_status');
    } catch (e) {}
    if (st) S.vault.status = st;
    if (S.overlay === 'vault') renderVault();
    toast('success', '已删除条目', '');
  } catch (e) {
    toast('error', '删除失败', String(e && e.message ? e.message : e));
  }
}

function vaultBack() {
  const v = S.vault;
  if (v.view === 'generator') {
    v.view = v.genReturn === 'form' && v.draft ? 'form' : 'list';
    renderVault();
    return;
  }
  if (v.view === 'form') v.draft = null;
  if (v.view === 'security') v.confirmRegen = false;
  v.view = 'list';
  renderVault();
}

async function vaultGenerate() {
  const g = S.vault.gen;
  if (!g.upper && !g.lower && !g.digits && !g.symbols) {
    toast('warn', '至少选择一种字符类型', '密码生成器需要至少一种字符集');
    return;
  }
  try {
    const val = await invoke('vault_generate_password', {
      length: g.length,
      upper: g.upper,
      lower: g.lower,
      digits: g.digits,
      symbols: g.symbols,
    });
    if (typeof val !== 'string') return;
    g.value = val;
    const el = $('#vault-gen-value');
    if (el) el.value = val;
  } catch (e) {
    toast('error', '生成密码失败', String(e && e.message ? e.message : e));
  }
}

let vaultGenTimer = 0;
function scheduleVaultGenerate() {
  clearTimeout(vaultGenTimer);
  vaultGenTimer = setTimeout(vaultGenerate, 120);
}

/* --- 安全设置 / 导入导出 / 自动锁定 --- */
async function vaultChangePassword() {
  if (S.vault.busy) return;
  const oldV = ($('#vs-old') || {}).value || '';
  const newV = ($('#vs-new') || {}).value || '';
  const new2 = ($('#vs-new2') || {}).value || '';
  if (!oldV) return setVaultMsg('#vs-msg', '请输入当前主密码');
  if (newV.length < 8) return setVaultMsg('#vs-msg', '新主密码至少 8 个字符');
  if (newV !== new2) return setVaultMsg('#vs-msg', '两次输入的新主密码不一致');
  S.vault.busy = true;
  try {
    const st = await invoke('vault_change_password', { old: oldV, new: newV });
    if (st) S.vault.status = st;
    renderVault();
    toast('success', '主密码已修改', '下次解锁请使用新主密码；恢复码继续有效');
  } catch (e) {
    setVaultMsg('#vs-msg', String(e && e.message ? e.message : e));
  } finally {
    S.vault.busy = false;
  }
}

async function vaultRegenerateRecovery() {
  if (S.vault.busy) return;
  S.vault.busy = true;
  try {
    const res = await invoke('vault_regenerate_recovery');
    S.vault.confirmRegen = false;
    S.vault.recoveryCode = (res && res.recoveryCode) || '';
    S.vault.recoveryTitle = '新的恢复码';
    renderVault();
  } catch (e) {
    toast('error', '生成恢复码失败', String(e && e.message ? e.message : e));
  } finally {
    S.vault.busy = false;
  }
}

async function vaultOsToggle(enable) {
  try {
    const st = enable ? await invoke('vault_os_enable') : await invoke('vault_os_disable');
    if (st) S.vault.status = st;
    if (S.overlay === 'vault') renderVault();
    if (S.overlay === 'settings') {
      const card = $('#s-vault-card');
      if (card) card.innerHTML = vaultCardHtml();
    }
    toast('success', enable ? '已开启系统免密解锁' : '已关闭系统免密解锁', enable ? `解锁时可使用 ${osUnlockName(st && st.platform_os, true) || '系统钥匙串'}` : '解锁时需输入主密码或恢复码');
  } catch (e) {
    toast('error', enable ? '开启失败' : '关闭失败', String(e && e.message ? e.message : e));
  }
}

async function vaultSetAutoLock(minutes) {
  try {
    const st = await invoke('vault_set_auto_lock', { minutes: Number(minutes) || 0 });
    applyVaultStatus(st);
  } catch (e) {
    toast('error', '设置失败', String(e && e.message ? e.message : e));
    if (S.overlay === 'settings') {
      const card = $('#s-vault-card');
      if (card) card.innerHTML = vaultCardHtml();
    }
  }
}

async function readVaultImportFile(file) {
  let content = '';
  try {
    content = await file.text();
  } catch (e) {
    toast('error', '读取文件失败', String(e && e.message ? e.message : e));
    return;
  }
  if (!content.trim()) {
    toast('info', '文件为空', '没有可导入的内容');
    return;
  }
  let encrypted = false;
  try {
    const o = JSON.parse(content);
    encrypted = !!o && o.format === 'pinea-vault-export';
  } catch (e) {}
  S.vault.importFile = { name: file.name, content, encrypted };
  S.vault.importResult = null;
  if (S.overlay === 'vault' && S.vault.view === 'transfer') renderVault();
}

async function vaultImportStart() {
  const imp = S.vault.importFile;
  if (!imp || S.vault.busy) return;
  const pass = ($('#vault-import-pass') || {}).value || '';
  if (imp.encrypted && !pass) return setVaultMsg('#vault-import-msg', '请输入备份口令');
  setVaultMsg('#vault-import-msg', '');
  S.vault.busy = true;
  try {
    const args = { content: imp.content };
    if (imp.encrypted) args.passphrase = pass;
    const report = await invoke('vault_import', args);
    S.vault.importResult = report || null;
    S.vault.importFile = null;
    let st = null;
    try {
      st = await invoke('vault_status');
    } catch (e) {}
    if (st) S.vault.status = st;
    await loadVaultEntries();
    if (S.overlay === 'vault') renderVault();
    const n = (report && (report.imported || 0) + (report.updated || 0)) || 0;
    if (n > 0) toast('success', '导入完成', `新增 ${report.imported || 0} 条，更新 ${report.updated || 0} 条`);
    else toast('info', '没有导入新条目', '文件里没有可导入的密码，或条目都已存在');
  } catch (e) {
    setVaultMsg('#vault-import-msg', String(e && e.message ? e.message : e));
  } finally {
    S.vault.busy = false;
  }
}

async function vaultExport() {
  if (S.vault.busy) return;
  const p1 = ($('#vault-export-pass') || {}).value || '';
  const p2 = ($('#vault-export-pass2') || {}).value || '';
  if (p1.length < 8) return setVaultMsg('#vault-export-msg', '备份口令至少 8 个字符');
  if (p1 !== p2) return setVaultMsg('#vault-export-msg', '两次输入的备份口令不一致');
  setVaultMsg('#vault-export-msg', '');
  S.vault.busy = true;
  try {
    const res = await invoke('vault_export', { passphrase: p1 });
    S.vault.exportPath = (res && res.path) || '';
    if (S.overlay === 'vault') renderVault();
    toast('success', '已导出加密备份', S.vault.exportPath || '');
  } catch (e) {
    setVaultMsg('#vault-export-msg', String(e && e.message ? e.message : e));
  } finally {
    S.vault.busy = false;
  }
}

/* --- TOTP 实时码 --- */
async function fetchVaultTotp(id) {
  if (!S.vault.totpFetching || S.vault.totpFetching.has(id)) return;
  const failAt = S.vault.totpFail[id] || 0;
  if (Date.now() - failAt < 15000) return;
  S.vault.totpFetching.add(id);
  try {
    if (!S.vault.status || !S.vault.status.unlocked) return;
    const r = await invoke('vault_totp_code', { id });
    if (r && r.code) {
      S.vault.totp[id] = { code: r.code, remaining: r.remaining, period: r.period, at: Date.now() };
      delete S.vault.totpFail[id];
    }
  } catch (e) {
    S.vault.totpFail[id] = Date.now();
  } finally {
    S.vault.totpFetching.delete(id);
  }
}

function refreshVaultTotp() {
  if (!S.vault.status || !S.vault.status.unlocked) return;
  const need = S.vault.entries.filter((e) => e.has_totp && !S.vault.totp[e.id]);
  if (!need.length) {
    updateVaultTotpDom();
    return;
  }
  for (const e of need) fetchVaultTotp(e.id).then(updateVaultTotpDom);
}

function updateVaultTotpDom() {
  let refetch = false;
  for (const el of $$('[data-totp-id]')) {
    const id = el.dataset.totpId;
    const t = S.vault.totp[id];
    const b = el.querySelector('b');
    const s = el.querySelector('span');
    if (!t) {
      if (b) b.textContent = '······';
      if (s) s.textContent = '';
      continue;
    }
    const left = Math.max(0, (t.remaining || 0) - Math.floor((Date.now() - t.at) / 1000));
    if (b) b.textContent = t.code;
    if (s) s.textContent = `${left}s`;
    el.classList.toggle('soon', left <= 5);
    if (left <= 0 && !S.vault.totpFetching.has(id)) {
      S.vault.totp[id] = null;
      refetch = true;
      fetchVaultTotp(id).then(updateVaultTotpDom);
    }
  }
  if (refetch) {
    for (const id of Object.keys(S.vault.totp)) if (!S.vault.totp[id]) delete S.vault.totp[id];
  }
}

function ensureVaultTimer() {
  if (S.vault.timer) return;
  S.vault.timer = setInterval(vaultTick, 500);
}

function stopVaultTimer() {
  if (S.vault.timer) {
    clearInterval(S.vault.timer);
    S.vault.timer = null;
  }
}

function vaultTick() {
  if (S.overlay !== 'vault') {
    stopVaultTimer();
    return;
  }
  if (S.vault.retryUntil) {
    if (S.vault.retryUntil > Date.now()) syncVaultRetryUi();
    else {
      S.vault.retryUntil = 0;
      syncVaultRetryUi();
    }
  }
  if (S.vault.status && S.vault.status.unlocked && S.vault.view === 'list') updateVaultTotpDom();
}

async function onVaultUnlockRequest(p) {
  if (inIncognito()) return;
  const saveToken = p && p.saveToken ? String(p.saveToken) : '';
  S.vault.pendingSave = saveToken || null;
  S.vault.pendingFill = !saveToken;
  S.vault.unlockHost = (p && p.host) || '';
  S.vault.authMode = 'password';
  S.vault.view = 'list';
  S.vault.recoveryCode = '';
  S.vault.draft = null;
  const st = await refreshVaultStatus();
  if (!st || !st.available) return;
  if (st.unlocked) {
    S.vault.pendingFill = false;
    if (saveToken) {
      S.vault.pendingSave = null;
      S.vault.unlockHost = '';
      if (S.overlay === 'vault') await closeOverlay();
      try {
        await invoke('vault_save_prompt_answer', { token: saveToken, action: 'save' });
      } catch (e) {
        toast('error', '保存失败', String(e && e.message ? e.message : e));
      }
      return;
    }
    if (S.overlay === 'vault') renderVault();
    else await vaultFillActive();
    return;
  }
  if (S.overlay !== 'vault') await openOverlay('vault');
  else renderVault();
}

/* ------------------------------------------------------------------ */
/* Find in page                                                        */
/* ------------------------------------------------------------------ */
function openFind() {
  if (!activeNode()) {
    toast('info', '没有打开的页面', '页内查找仅在标签页加载后可用');
    return;
  }
  S.find.open = true;
  $('#topbar').classList.add('finding');
  const inp = $('#find-input');
  inp.value = S.find.query;
  inp.focus();
  inp.select();
  updateFindUI();
}

function closeFind() {
  if (!S.find.open) return;
  S.find.open = false;
  $('#topbar').classList.remove('finding');
  const a = activeNode();
  if (a) {
    invoke('clear_find', { id: a.id }).catch(() => {});
    invoke('activate_tab', { id: a.id })
      .then((snap) => snap && snap.groups && setSnapshot(snap))
      .catch(() => {});
  }
  S.find.query = '';
  S.find.count = 0;
  S.find.index = -1;
  const inp = $('#find-input');
  if (inp) inp.value = '';
  updateFindUI();
}

async function runFind(forward) {
  const a = activeNode();
  if (!a || !S.find.query) return;
  try {
    const res = await invoke('find_in_page', { id: a.id, query: S.find.query, forward });
    S.find.count = res.count || 0;
    S.find.index = res.index;
    updateFindUI();
  } catch (e) {}
}

function updateFindUI() {
  const el = $('#find-count');
  if (!el) return;
  if (!S.find.query) {
    el.textContent = '';
    el.classList.remove('none');
  } else if (!S.find.count) {
    el.textContent = '无结果';
    el.classList.add('none');
  } else {
    el.textContent = `${S.find.index + 1}/${S.find.count}`;
    el.classList.remove('none');
  }
}

/* ------------------------------------------------------------------ */
/* Context menu & hover card                                           */
/* ------------------------------------------------------------------ */
const ctxRoot = $('#ctx-root');

function closeCtxMenu() {
  if (ctxRoot.innerHTML) ctxRoot.innerHTML = '';
  S.ctxItems = [];
}

function openCtxMenu(x, y, items) {
  S.ctxItems = items;
  const html = items
    .map((it) =>
      it.sep
        ? '<div class="ctx-sep"></div>'
        : `<div class="ctx-item ${it.danger ? 'danger' : ''} ${it.disabled ? 'disabled' : ''}" data-ctx-id="${esc(it.id)}">
            <span style="display:grid;place-items:center;width:14px;height:14px">${it.icon || ''}</span>
            <span class="ctx-label">${esc(it.label)}</span>
            ${it.kbd ? `<span class="ctx-kbd">${esc(it.kbd)}</span>` : ''}
          </div>`
    )
    .join('');
  ctxRoot.innerHTML = `<div class="ctx-menu">${html}</div>`;
  const menu = ctxRoot.querySelector('.ctx-menu');
  const mw = menu.offsetWidth;
  const mh = menu.offsetHeight;
  const maxX = S.overlay ? window.innerWidth - mw - 8 : Math.max(8, sidebarPx() - mw - 6);
  const px = Math.max(8, Math.min(x, maxX));
  const py = Math.max(8, Math.min(y, window.innerHeight - mh - 8));
  menu.style.left = `${px}px`;
  menu.style.top = `${py}px`;
}

ctxRoot.addEventListener('click', (e) => {
  const row = e.target.closest('[data-ctx-id]');
  if (!row) return;
  const item = S.ctxItems.find((i) => i.id === row.dataset.ctxId);
  closeCtxMenu();
  if (item && !item.disabled && item.action) item.action();
});

function openTabMenu(x, y, id) {
  const n = findNode(id);
  if (!n) return;
  const s = S.snap;
  const items = [];
  if (n.state === 'archived') {
    items.push({ id: 'open', label: '恢复并打开', icon: ICONS.external, action: () => activateTab(id, true) });
    // 收藏节点恢复后仍留在「收藏」，不提供「恢复到默认分组」以免误解。
    if (!n.retained) {
      items.push({ id: 'restore', label: '恢复到默认分组', icon: ICONS.archive, action: () => runCmd('restore_archived', { id }) });
    }
    items.push({ sep: true });
    items.push({
      id: 'del',
      label: '彻底删除',
      icon: ICONS.trash,
      danger: true,
      action: () => confirmAction('彻底删除标签', `「${n.title || n.url}」将从标签树中永久删除，且不会进入历史记录。`, '删除', true, () => runCmd('delete_node', { id })),
    });
  } else if (n.incognito) {
    items.push({ id: 'open', label: '打开', icon: ICONS.external, action: () => activateTab(id) });
    items.push({ id: 'force', label: '在新无痕标签中打开', icon: ICONS.plus, action: () => openForceNew(n.url) });
    items.push({ id: 'to-normal', label: '在普通工作区打开', icon: ICONS.external, action: () => openInNormal(n.url) });
    items.push({ sep: true });
    items.push({ id: 'retain', label: '收藏到普通工作区（显式保存）', icon: ICONS.star, action: () => runCmd('toggle_retained', { id }) });
    if ((n.state === 'live' || n.state === 'warm' || n.state === 'preload') && s.active_tab !== id) {
      items.push({ id: 'cold', label: '立即冷存', icon: ICONS.moon, action: () => runCmd('cold_tab', { id }) });
    }
    items.push({ sep: true });
    items.push({ id: 'close', label: '关闭标签页（不留记录）', icon: ICONS.x, kbd: `${MOD()}W`, action: () => closeTab(id) });
  } else {
    items.push({ id: 'open', label: '打开', icon: ICONS.external, action: () => activateTab(id) });
    items.push({ id: 'force', label: '在新标签中强制打开', icon: ICONS.plus, action: () => openForceNew(n.url) });
    items.push({ id: 'to-incognito', label: '在无痕工作区打开', icon: ICONS.eyeOff, action: () => openInIncognito(n.url) });
    items.push({ sep: true });
    items.push({ id: 'pin', label: n.pinned ? '取消固定' : '固定标签', icon: ICONS.pin, action: () => runCmd('toggle_pin', { id }) });
    items.push({ id: 'retain', label: n.retained ? '取消收藏' : '收藏标签（关闭后归档）', icon: ICONS.star, action: () => runCmd('toggle_retained', { id }) });
    if ((n.state === 'live' || n.state === 'warm' || n.state === 'preload') && s.active_tab !== id) {
      items.push({ id: 'cold', label: '立即冷存', icon: ICONS.moon, action: () => runCmd('cold_tab', { id }) });
    }
    const others = s.groups.filter((g) => g.kind !== 'archive' && g.id !== n.group_id);
    if (others.length) {
      items.push({ sep: true });
      for (const g of others.slice(0, 4)) {
        items.push({ id: `mv-${g.id}`, label: `移到「${g.name}」`, icon: ICONS.folder, action: () => runCmd('move_tab', { id, groupId: g.id }) });
      }
    }
    items.push({ sep: true });
    items.push({ id: 'close', label: '关闭标签页', icon: ICONS.x, kbd: `${MOD()}W`, action: () => closeTab(id) });
  }
  openCtxMenu(x, y, items);
}

function openGroupMenu(x, y, gid) {
  const g = S.snap.groups.find((x) => x.id === gid);
  if (!g) return;
  const items = [];
  if (g.kind === 'incognito') {
    items.push({ id: 'cold', label: '整组冷存', icon: ICONS.moon, action: () => runCmd('cold_group', { id: gid }) });
    items.push({ sep: true });
    items.push({ id: 'close-incognito', label: '关闭无痕工作区', icon: ICONS.eyeOff, action: () => confirmCloseIncognito() });
    openCtxMenu(x, y, items);
    return;
  }
  if (g.kind !== 'archive' && g.kind !== 'bookmarks') {
    items.push({ id: 'cold', label: '整组冷存', icon: ICONS.moon, action: () => runCmd('cold_group', { id: gid }) });
    items.push({
      id: 'arch',
      label: '整组归档',
      icon: ICONS.archive,
      disabled: !g.nodes.length,
      action: () =>
        confirmAction('归档分组', `「${g.name}」中的 ${g.nodes.length} 个标签将移入已归档，可随时恢复。`, '归档', false, () => runCmd('archive_group', { id: gid })),
    });
  }
  if (g.kind === 'custom') {
    items.push({
      id: 'rename',
      label: '重命名',
      icon: ICONS.edit,
      action: () => {
        S.renamingGroup = gid;
        renderSidebar();
      },
    });
    items.push({ sep: true });
    items.push({
      id: 'del',
      label: '删除分组',
      icon: ICONS.trash,
      danger: true,
      action: () => confirmAction('删除分组', `「${g.name}」中的标签会移回默认分组，不会丢失。`, '删除分组', true, () => runCmd('delete_group', { id: gid })),
    });
  }
  if (items.length) openCtxMenu(x, y, items);
}

let hoverTimer = null;
let hoverHideTimer = null;
let preloadTimer = null;
let preloadRowId = null;
const preloadedTabs = new Set();

/** 悬停冷标签约 300ms 后请 Rust 在后台建好（隐藏的）页面 webview：
    点击时只需显示一个已经在加载的页面，省掉冷恢复的等待。
    已加载标签上限由 Rust 侧再兜底，这里先挡一遍免得白发请求。 */
function schedulePreload(id) {
  if (preloadRowId === id) return;
  preloadRowId = id;
  clearTimeout(preloadTimer);
  preloadTimer = setTimeout(() => preloadTabById(id), 300);
}

function preloadTabById(id) {
  const n = findNode(id);
  if (!n || n.kind === 'folder' || n.state !== 'cold' || preloadedTabs.has(id)) return;
  const b = S.snap && S.snap.budget;
  if (b && b.loaded >= b.cap) return;
  preloadedTabs.add(id);
  invoke('preload_tab', { id }).catch(() => {});
}
function hideHoverCard() {
  clearTimeout(hoverHideTimer);
  const el = $('.hover-card');
  if (el) el.remove();
}
function scheduleHoverShow(id, delay = 380) {
  clearTimeout(hoverTimer);
  hoverTimer = setTimeout(() => showHoverCard(id), delay);
}
/** 指针离开标签行且不在卡片上：宽限 420ms 后收起，再从鼠标当前所在行补弹
    卡片（从行移向卡片的路上会短暂扫过空隙，宽限期内到达卡片即取消）。 */
function scheduleHoverHide() {
  clearTimeout(hoverHideTimer);
  hoverHideTimer = setTimeout(hideHoverCardThenResume, 420);
}
/** 卡片关闭后，如果鼠标已停在另一行上，再补弹该行的卡片。 */
function hideHoverCardThenResume() {
  hideHoverCard();
  const row = document.querySelector(
    '.tab-row.state-cold:not(.folder):hover, .tab-row.state-archived:not(.folder):hover'
  );
  if (row) scheduleHoverShow(row.dataset.id);
}
function showHoverCard(id) {
  const n = findNode(id);
  if (!n || S.overlay) return;
  const row = document.querySelector(`.tab-row[data-id="${id}"]`);
  if (!row) return;
  hideHoverCard();
  const rect = row.getBoundingClientRect();
  const lastVisit = n.state === 'archived' && n.archived_at ? `归档于 ${fmtRel(n.archived_at)}` : `最后访问 ${fmtRel(n.accessed_at)}`;
  const action = n.state === 'archived' ? '恢复并打开' : '恢复页面';
  const card = document.createElement('div');
  card.className = 'hover-card';
  card.innerHTML = `<div class="hc-head">${favWrap(n)}<div class="hc-title">${esc(n.title || n.url)}</div></div>
    <div class="hc-url">${esc(n.url)}</div>
    <div class="hc-meta">
      <span class="hc-path">${esc(n.path || '')}</span>
      <span class="hc-row"><span>${lastVisit}</span></span>
    </div>
    <div class="hc-actions"><button class="btn primary" data-hc-open="1">${action}</button></div>`;
  // 鼠标移入卡片时保持显示，避免「刚移过去就消失」。
  card.addEventListener('mouseenter', () => {
    clearTimeout(hoverHideTimer);
    clearTimeout(hoverTimer);
  });
  card.addEventListener('mouseleave', () => {
    hoverHideTimer = setTimeout(hideHoverCardThenResume, 180);
  });
  const openBtn = card.querySelector('[data-hc-open]');
  if (openBtn) {
    openBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      clearTimeout(hoverTimer);
      hideHoverCard();
      activateTab(n.id, n.state === 'archived');
    });
  }
  ctxRoot.appendChild(card);
  const cw = 244;
  const left = Math.max(8, Math.min(rect.right - cw - 4, sidebarPx() - cw - 8));
  const ch = card.offsetHeight;
  const vh = window.innerHeight;
  // Prefer below the row so the hovered tab stays readable; flip above if tight.
  let top;
  if (rect.bottom + 8 + ch <= vh - 8) top = rect.bottom + 8;
  else if (rect.top - ch - 8 >= 8) top = rect.top - ch - 8;
  else top = Math.max(8, Math.min(rect.top - 6, vh - ch - 8));
  card.style.left = `${left}px`;
  card.style.top = `${top}px`;
}

/* ------------------------------------------------------------------ */
/* Toasts                                                              */
/* ------------------------------------------------------------------ */
function toast(kind, title, text, actions) {
  const id = ++S.toastSeq;
  const acts = Array.isArray(actions) ? actions.filter((a) => a && a.id && a.label) : [];
  S.toasts.push({ id, kind, title, text, actions: acts });
  renderToasts();
  // Action toasts (download finished: 打开文件 / 打开所在文件夹) stay up
  // long enough to click; plain toasts keep the short dwell.
  setTimeout(
    () => dismissToast(id),
    acts.length ? 15000 : 4200
  );
}

function dismissToast(id) {
  const t = S.toasts.find((x) => x.id === id);
  if (t) {
    if (t.out) return;
    t.out = true;
  }
  const el = document.querySelector(`.toast[data-tid="${id}"]`);
  if (el) {
    el.classList.add('out');
    setTimeout(() => {
      S.toasts = S.toasts.filter((t) => t.id !== id);
      renderToasts();
    }, 200);
  } else {
    S.toasts = S.toasts.filter((t) => t.id !== id);
    renderToasts();
  }
}

function toastProgressHtml(t) {
  if (!t.progress) return '';
  return `<div class="dl-prog"><div class="dl-bar"><i></i></div><span class="dl-prog-text">${esc(t.pgtext || '准备中…')}</span></div>`;
}

function toastActionsHtml(t) {
  if (!t.actions || !t.actions.length) return '';
  return `<div class="toast-actions">${t.actions
    .map(
      (a) =>
        `<button class="btn toast-act" data-action="${esc(a.id)}"${a.dlid != null ? ` data-dlid="${a.dlid}"` : ''} data-path="${esc(a.path || '')}" data-tid="${t.id}">${esc(a.label)}</button>`
    )
    .join('')}</div>`;
}

function toastListHtml(list) {
  return list
    .map((t) => {
      const ico = t.progress
        ? ICONS.download
        : t.kind === 'success'
          ? ICONS.check
          : t.kind === 'error' || t.kind === 'warn'
            ? ICONS.alert
            : ICONS.info;
      return `<div class="toast ${t.kind}${t.progress ? ' dl-progress' : ''}" data-tid="${t.id}"${t.dlId !== undefined ? ` data-dlid="${t.dlId}"` : ''}>
        <span class="toast-ico">${ico}</span>
        <div class="toast-body"><div class="toast-title">${esc(t.title)}</div><div class="toast-text">${esc(t.text)}</div>${toastProgressHtml(t)}${toastActionsHtml(t)}</div>
        ${t.actions && t.actions.length ? `<button class="toast-close" data-action="toast-close" data-tid="${t.id}" title="关闭">${ICONS.x}</button>` : ''}
      </div>`;
    })
    .join('');
}

function renderToasts() {
  // 浮层打开时遮罩（z-index 1000）会盖住侧栏里的 toast，此时改挂到
  // #toast-layer（z-index 高于遮罩），保证提示始终清晰可见；同一时刻只渲染一份，
  // 避免选择器命中重复节点。
  const inOverlay = !!S.overlay;
  // 下载面板已逐条展示进度与暂停/继续/停止操作，下载类提示不再浮在面板上重复一遍；
  // 关闭面板后仍按原计时显示（或已到期）。
  const visible =
    S.overlay === 'downloads' ? S.toasts.filter((t) => t.dlId === undefined) : S.toasts;
  const html = toastListHtml(visible);
  const box = $('#toasts');
  if (box) box.innerHTML = inOverlay ? '' : html;
  const layer = $('#toast-layer');
  if (layer) layer.innerHTML = inOverlay ? html : '';
  const tt = $('#top-toast');
  if (tt) {
    const last = visible[visible.length - 1];
    if (last) {
      tt.className = `top-toast show ${last.kind}${last.progress ? ' dl-progress' : ''}`;
      tt.dataset.tid = String(last.id);
      const ico = last.progress
        ? ICONS.download
        : last.kind === 'success'
          ? ICONS.check
          : last.kind === 'error' || last.kind === 'warn'
            ? ICONS.alert
            : ICONS.info;
      const prog = last.progress
        ? `<span class="tt-prog"> · ${esc(last.pgtext || '准备中…')}</span>`
        : '';
      tt.innerHTML = `<span class="toast-ico">${ico}</span><span class="tt-title">${esc(last.title)}</span><span class="tt-text">${esc(last.text)}${prog}</span>${toastActionsHtml(last)}`;
    } else {
      tt.className = 'top-toast';
      delete tt.dataset.tid;
      tt.innerHTML = '';
    }
  }
}

/* --- download progress ------------------------------------------------- */
/** 收到 download-progress：更新下载中的 toast / 下载面板行，不重建 DOM。 */
function onDownloadProgress(p) {
  if (!p || p.id === undefined) return;
  const rec = ((S.snap && S.snap.downloads) || []).find((d) => d.id === p.id);
  // 只跟踪当前仍处于下载中的记录；完成后的迟到事件直接丢弃。
  if (!rec || rec.state !== 'downloading') return;
  S.dlProgress[p.id] = {
    received: Math.max(0, Number(p.received) || 0),
    speed: Math.max(0, Number(p.speed) || 0),
  };
  const text = dlProgressText(S.dlProgress[p.id]);
  let t = S.toasts.find((x) => x.dlId === p.id);
  let fresh = false;
  if (!t) {
    t = {
      id: ++S.toastSeq,
      kind: 'info',
      progress: true,
      dlId: p.id,
      dlState: 'downloading',
      title: '正在下载',
      text: p.filename || rec.filename || '',
      actions: dlActions(rec),
      pgtext: text,
    };
    S.toasts.push(t);
    fresh = true;
  } else if (!t.progress || t.dlState !== 'downloading') {
    // 从「已暂停 / 正在暂停」恢复为下载中。
    if (t.timer) {
      clearTimeout(t.timer);
      t.timer = 0;
    }
    t.kind = 'info';
    t.progress = true;
    t.dlState = 'downloading';
    t.title = '正在下载';
    t.text = p.filename || rec.filename || t.text;
    t.actions = dlActions(rec);
    t.pgtext = text;
    fresh = true;
  } else {
    t.pgtext = text;
  }
  if (fresh) {
    renderToasts();
  } else {
    document
      .querySelectorAll(`.toast[data-tid="${t.id}"] .dl-prog-text`)
      .forEach((el) => (el.textContent = text));
    const tt = $('#top-toast');
    if (tt && tt.dataset.tid === String(t.id)) {
      const el = tt.querySelector('.tt-prog');
      if (el) el.textContent = ` · ${text}`;
    }
  }
  if (S.overlay === 'downloads') {
    const row = overlayRoot.querySelector(`.dl-row[data-dlid="${p.id}"]`);
    const el = row && row.querySelector('.dl-prog-text');
    if (el) el.textContent = text;
  }
}

/** 下载记录状态变化时同步进度数据与下载 toast（进度 → 已暂停 / 继续 / 清理）。 */
function pruneDownloadProgress(snap) {
  const list = snap.downloads || [];
  const byId = new Map(list.map((d) => [d.id, d]));
  const active = new Set(list.filter((d) => d.state === 'downloading').map((d) => d.id));
  for (const key of Object.keys(S.dlProgress)) {
    if (!active.has(Number(key))) delete S.dlProgress[key];
  }
  for (const t of [...S.toasts]) {
    if (t.dlId === undefined) continue;
    const rec = byId.get(t.dlId);
    if (!rec || (rec.state !== 'downloading' && rec.state !== 'pausing' && rec.state !== 'paused')) {
      dismissToast(t.id);
      continue;
    }
    if (rec.state === 'paused' && t.dlState !== 'paused') {
      if (t.timer) clearTimeout(t.timer);
      t.dlState = 'paused';
      t.progress = false;
      t.kind = 'info';
      t.title = '已暂停';
      t.text = rec.filename;
      t.actions = dlActions(rec);
      t.pgtext = '';
      renderToasts();
      const tid = t.id;
      t.timer = setTimeout(() => dismissToast(tid), 15000);
    } else if (rec.state === 'pausing' && t.dlState !== 'pausing') {
      if (t.timer) {
        clearTimeout(t.timer);
        t.timer = 0;
      }
      t.dlState = 'pausing';
      t.progress = false;
      t.kind = 'info';
      t.title = '正在暂停';
      t.text = rec.filename;
      t.actions = [];
      t.pgtext = '';
      renderToasts();
    } else if (rec.state === 'downloading' && !t.progress) {
      if (t.timer) {
        clearTimeout(t.timer);
        t.timer = 0;
      }
      t.dlState = 'downloading';
      t.progress = true;
      t.kind = 'info';
      t.title = '正在下载';
      t.text = rec.filename;
      t.actions = dlActions(rec);
      t.pgtext = dlProgressText(S.dlProgress[rec.id]);
      renderToasts();
    }
  }
}

/* ------------------------------------------------------------------ */
/* Global events                                                       */
/* ------------------------------------------------------------------ */
let sidebarFrame = 0;
function scheduleSidebarRender() {
  if (sidebarFrame) return;
  sidebarFrame = requestAnimationFrame(() => {
    sidebarFrame = 0;
    renderSidebar();
  });
}

function setSnapshot(snap) {
  if (!snap) return;
  S.snap = snap;
  pruneDownloadProgress(snap);
  scheduleSidebarRender();
  updateTopbar();
  renderStartPage();
  renderStageSkeleton();
  if (S.overlay === 'budget') renderBudget(false);
  else if (S.overlay === 'settings') syncSettingsUi();
  else if (S.overlay === 'downloads') renderDownloads();
  else if (S.overlay === 'ai') syncAiCard();
  else if (S.overlay === 'omnibox') updateOmniList(false);
  else if (S.overlay === 'tabs') renderTabsPanel();
  if (S.aiPanel.open) {
    const changed = syncAiPanelSession();
    updateAiPanelChrome();
    if (changed) renderAiMessages();
  }
}

async function handleAction(action, el, e) {
  const id = el.dataset.id;
  switch (action) {
    case 'activate':
      activateTab(id);
      break;
    case 'close-tab':
      e.stopPropagation();
      closeTab(id);
      break;
    case 'toggle-group':
      if (S.renamingGroup === id) break;
      runCmd('toggle_group', { id });
      break;
    case 'toggle-folder':
      runCmd('toggle_folder', { id });
      break;
    case 'toggle-site-fold': {
      const key = el.dataset.key;
      if (S.siteFolds.has(key)) S.siteFolds.delete(key);
      else S.siteFolds.add(key);
      renderSidebar();
      break;
    }
    case 'delete-folder':
      e.stopPropagation();
      confirmFolderDelete(id);
      break;
    case 'group-menu':
      e.stopPropagation();
      openGroupMenu(e.clientX, e.clientY, id);
      break;
    case 'new-tab':
      newTabFromShell();
      break;
    case 'open-tabs':
      if (S.overlay === 'tabs') closeOverlay();
      else openOverlay('tabs');
      break;
    case 'collapse-sidebar':
      runCmd('set_sidebar', { collapsed: true });
      break;
    case 'expand-sidebar':
      runCmd('set_sidebar', { collapsed: false });
      break;
    case 'toggle-ws-menu':
      S.wsMenuOpen = !S.wsMenuOpen;
      S.wsCreating = false;
      renderSidebar();
      break;
    case 'switch-ws':
      S.wsMenuOpen = false;
      S.wsCreating = false;
      runCmd('switch_workspace', { id });
      break;
    case 'delete-ws': {
      e.stopPropagation();
      const w = S.snap.workspaces.find((x) => x.id === id);
      if (!w) break;
      S.wsMenuOpen = false;
      confirmAction('删除工作区', `「${w.name}」中的分组与全部标签将被删除，此操作不可撤销。`, '删除工作区', true, () => runCmd('delete_workspace', { id }));
      break;
    }
    case 'new-ws':
      S.wsCreating = true;
      renderSidebar();
      break;
    case 'open-incognito':
      S.wsMenuOpen = false;
      runCmd('open_incognito', {});
      break;
    case 'close-incognito':
      e.stopPropagation();
      S.wsMenuOpen = false;
      confirmCloseIncognito();
      break;
    case 'new-group': {
      const snap = await runCmd('create_group', { name: '新分组' });
      if (snap) {
        const custom = snap.groups.filter((g) => g.kind === 'custom');
        const last = custom[custom.length - 1];
        if (last) {
          S.renamingGroup = last.id;
          renderSidebar();
        }
      }
      break;
    }
    case 'open-budget':
      openOverlay('budget');
      break;
    case 'open-settings':
      openOverlay('settings');
      break;
    case 'close-devtools':
      invoke('close_devtools').catch(() => {});
      break;
    case 'ai-save-config':
      await saveAiConfig();
      break;
    case 'ai-clear-key':
      await clearAiKey();
      break;
    case 'ai-test':
      await testAiConnection();
      break;
    case 'set-font-size':
      if (S.snap && S.snap.settings.font_size !== el.dataset.value) {
        updateSettings({ fontSize: el.dataset.value });
      }
      break;
    case 'data-clean-run':
      await runDataClean();
      break;
    case 'set-default-browser':
      await setDefaultBrowser();
      break;
    case 'pick-download-dir':
      await pickDownloadDir();
      break;
    case 'reset-download-dir':
      await updateSettings({ downloadDir: '' });
      break;
    case 'open-download':
    case 'reveal-download': {
      if (el.dataset.tid) dismissToast(+el.dataset.tid);
      try {
        await invoke(action === 'open-download' ? 'open_download' : 'reveal_download', {
          path: el.dataset.path || '',
        });
      } catch (e) {
        toast('error', '打开失败', String(e && e.message ? e.message : e));
      }
      break;
    }
    case 'pause-download':
    case 'resume-download':
    case 'stop-download': {
      const dlid = Number(el.dataset.dlid);
      if (!dlid) break;
      const verb = action === 'pause-download' ? '暂停' : action === 'resume-download' ? '继续' : '停止';
      const cmd =
        action === 'pause-download'
          ? 'pause_download'
          : action === 'resume-download'
            ? 'resume_download'
            : 'cancel_download';
      el.disabled = true;
      try {
        await invoke(cmd, { id: dlid });
      } catch (e) {
        el.disabled = false;
        toast('error', `${verb}失败`, String(e && e.message ? e.message : e));
      }
      break;
    }
    case 'toast-close':
      dismissToast(+el.dataset.tid);
      break;
    case 'chrome-import':
      await importChromeData();
      break;
    case 'recheck-import':
      await refreshChromeImport();
      break;
    case 'open-full-disk-access':
      try {
        await invoke('open_full_disk_access');
        toast('info', '已打开系统设置', '在「隐私与安全性 → 完全磁盘访问权限」中勾选松针，然后重启松针。');
      } catch (e) {
        toast('error', '打开失败', String(e && e.message ? e.message : e));
      }
      break;
    case 'default-prompt-set':
      hideDefaultPrompt();
      await setDefaultBrowser();
      break;
    case 'default-prompt-dismiss':
      await dismissDefaultPrompt();
      break;
    case 'default-prompt-close':
      // 只是本次收起，不写"不再提醒"，下次启动仍会提示。
      hideDefaultPrompt();
      break;
    case 'update-check':
      await checkForUpdate(true);
      break;
    case 'update-apply':
      applyUpdate();
      break;
    case 'update-releases':
      await closeOverlayThen(() =>
        invoke('open_url', { url: UPDATE_RELEASES_URL, opts: { forceNew: true } })
      );
      break;
    case 'about-site':
      await closeOverlayThen(() =>
        invoke('open_url', { url: ABOUT_SITE_URL, opts: { forceNew: true } })
      );
      break;
    case 'open-downloads':
      openOverlay('downloads');
      break;
    case 'open-history':
      openHistory();
      break;
    case 'toggle-recent':
      S.recentOpen = !S.recentOpen;
      renderSidebar();
      break;
    case 'restore-closed':
      await closeOverlayThen(() => invoke('restore_closed', { id: Number(id) }));
      break;
    case 'history-open':
      await closeOverlayThen(() =>
        invoke('open_url', { url: el.dataset.url, opts: { forceNew: true } })
      );
      break;
    case 'history-del':
      e.stopPropagation();
      deleteHistory(Number(id));
      break;
    case 'history-more':
      loadHistory(false);
      break;
    case 'history-clear':
      confirmAction(
        '清空历史记录',
        '全部访问记录将被永久删除，此操作不可撤销。不影响已保留的标签与收藏。',
        '清空',
        true,
        async () => {
          await invoke('history_clear');
          S.history.items = [];
          S.history.total = 0;
          toast('success', '历史已清空', '');
        }
      );
      break;
    case 'open-ai':
      openOverlay('ai');
      break;
    case 'open-ai-panel':
      await toggleAiPanel();
      break;
    case 'close-ai-panel':
      await closeAiPanel();
      break;
    case 'ai-panel-new':
      if (S.aiPanel.busy) break;
      S.aiPanel.messages = [];
      S.aiPanel.ctx = null;
      renderAiPanel();
      focusAiPanelInput();
      break;
    case 'ai-send':
      await runPageQuestion();
      break;
    case 'ai-quick':
      await runAiQuick(el.dataset.kind || '');
      break;
    case 'ai-cite':
      await aiCiteClick(el.dataset.cite || '', el);
      break;
    case 'ai-copy-table':
      await aiCopyTable(el.dataset.mid, el.dataset.table);
      break;
    case 'ai-export-table':
      await aiExportTable(el.dataset.table);
      break;
    case 'ai-mode':
      setAiPanelMode(el.dataset.mode || 'chat');
      break;
    case 'ai-agent-run':
      await runAgentTask();
      break;
    case 'ai-agent-stop':
      await stopAgentTask();
      break;
    case 'ai-agent-approve':
      await answerAgentConfirm(true);
      break;
    case 'ai-agent-deny':
      await answerAgentConfirm(false);
      break;
    case 'ai-agent-copy': {
      // 历史详情里的「复制」复制该历史任务的执行结果，其余复制当前任务结果。
      const d = S.agent.historyDetail;
      const text = (d && d.task && d.task.summary) || S.agent.summary;
      if (text && await copyText(text)) toast('success', '已复制', '');
      break;
    }
    case 'ai-agent-new':
      agentReset();
      S.agent.historyOpen = false;
      renderAgentView();
      break;
    case 'ai-agent-global-view': {
      // 跳到任务当前标签：切过去后该任务的槽位会恢复出运行态。
      const run = S.agent.run;
      if (run && run.tabId) setSnapshot(await invoke('activate_tab', { id: run.tabId }));
      break;
    }
    case 'ai-agent-global-stop': {
      const run = S.agent.run;
      if (!run || !run.taskId) break;
      run.status = '正在停止…';
      renderAgentView();
      try {
        await invoke('ai_agent_cancel', { taskId: run.taskId });
      } catch (err) {
        toast('error', '停止失败', String(err && err.message ? err.message : err));
      }
      break;
    }
    case 'ai-agent-global-approve':
    case 'ai-agent-global-deny': {
      const run = S.agent.run;
      if (!run || !run.taskId || !run.confirm) break;
      const allow = action === 'ai-agent-global-approve';
      run.confirm = null;
      run.status = allow ? '已允许，继续执行…' : '已拒绝，任务结束';
      renderAgentView();
      try {
        await invoke('ai_agent_confirm', {
          taskId: run.taskId,
          decision: allow ? 'approve' : 'deny',
        });
      } catch (err) {
        toast('error', '确认失败', String(err && err.message ? err.message : err));
      }
      break;
    }
    case 'ai-agent-history':
      await toggleAgentHistory();
      break;
    case 'ai-agent-history-close':
      S.agent.historyOpen = false;
      S.agent.historyDetail = null;
      S.agent.historyStepsOpen = false;
      renderAgentView();
      break;
    case 'ai-agent-history-steps':
      S.agent.historyStepsOpen = !S.agent.historyStepsOpen;
      renderAgentView();
      break;
    case 'ai-agent-history-back':
      S.agent.historyDetail = null;
      S.agent.historyStepsOpen = false;
      renderAgentView();
      break;
    case 'ai-agent-history-task':
      await openAgentHistoryTask(el.dataset.taskId);
      break;
    case 'ai-agent-history-resume': {
      const d = S.agent.historyDetail;
      const tabId = activeTabId();
      if (d && !d.readOnly && d.task && d.task.tabId === tabId) {
        const t = S.agent.tabs[tabId];
        if (t && t.taskId === d.task.taskId) {
          S.agent.historyOpen = false;
          S.agent.historyDetail = null;
          agentRestoreTab(tabId);
          renderAgentView();
        }
      }
      break;
    }
    case 'open-find':
      openFind();
      break;
    case 'focus-omnibox':
      focusOmni(false);
      break;
    case 'toggle-retain': {
      const a = activeNode();
      if (a) runCmd('toggle_retained', { id: a.id });
      break;
    }
    case 'zoom-reset':
      applyZoom(0);
      break;
    case 'cold-tab':
      runCmd('cold_tab', { id });
      break;
    case 'cap-dec':
      updateSettings({ loadedCap: Math.max(2, S.snap.budget.cap - 1) });
      break;
    case 'cap-inc':
      updateSettings({ loadedCap: Math.min(24, S.snap.budget.cap + 1) });
      break;
    case 'wl-add':
      addWhitelist();
      break;
    case 'wl-remove':
      removeWhitelist(el.dataset.domain);
      break;
    case 'confirm-yes': {
      const c = S.confirmData;
      S.confirmData = null;
      if (c && c.onConfirm) await closeOverlayThen(c.onConfirm);
      else await closeOverlay();
      break;
    }
    case 'confirm-no':
      closeOverlay();
      break;
    case 'perm-allow':
      answerPermission(true);
      break;
    case 'perm-deny':
      answerPermission(false);
      break;
    /* ---- 密码保险库 ---- */
    case 'open-vault':
      await openVaultOverlay();
      break;
    case 'vault-setup':
      await vaultSetup();
      break;
    case 'vault-recovery-ack': {
      S.vault.recoveryCode = '';
      S.vault.recoveryTitle = '';
      if (S.vault.status && S.vault.status.unlocked) await loadVaultEntries();
      if (S.overlay === 'vault') renderVault();
      break;
    }
    case 'vault-copy-recovery':
      await vaultCopy(S.vault.recoveryCode, '恢复码');
      break;
    case 'vault-auth-tab':
      S.vault.authMode = el.dataset.mode === 'recovery' ? 'recovery' : 'password';
      setVaultMsg('#vault-auth-msg', '');
      renderVault();
      break;
    case 'vault-unlock':
      await vaultUnlock('password');
      break;
    case 'vault-unlock-recovery':
      await vaultUnlock('recovery');
      break;
    case 'vault-unlock-os':
      await vaultUnlockOs();
      break;
    case 'vault-lock':
      await vaultLock();
      break;
    case 'vault-new':
      vaultNewEntry();
      break;
    case 'vault-edit':
      vaultEditEntry(id);
      break;
    case 'vault-delete':
      S.vault.confirmDelete = id;
      renderVault();
      break;
    case 'vault-delete-confirm':
      await vaultDeleteEntry(id);
      break;
    case 'vault-delete-cancel':
      S.vault.confirmDelete = null;
      renderVault();
      break;
    case 'vault-back':
      vaultBack();
      break;
    case 'vault-save':
      await vaultSaveForm();
      break;
    case 'vault-toggle-pass': {
      S.vault.showPass = !S.vault.showPass;
      const passEl = $('#vf-pass');
      if (passEl) {
        passEl.type = S.vault.showPass ? 'text' : 'password';
        el.innerHTML = S.vault.showPass ? ICONS.eyeOff : ICONS.eye;
      }
      break;
    }
    case 'vault-generate':
      syncDraftFromForm();
      S.vault.genReturn = 'form';
      S.vault.view = 'generator';
      renderVault();
      vaultGenerate();
      break;
    case 'vault-view-generator':
      S.vault.genReturn = 'list';
      S.vault.view = 'generator';
      renderVault();
      vaultGenerate();
      break;
    case 'vault-gen-regen':
      vaultGenerate();
      break;
    case 'vault-gen-copy':
      await vaultCopy(S.vault.gen.value, '密码');
      break;
    case 'vault-gen-use':
      if (S.vault.draft) {
        S.vault.draft.password = S.vault.gen.value;
        S.vault.showPass = true;
        S.vault.view = 'form';
        renderVault();
      }
      break;
    case 'vault-copy-user': {
      const e = S.vault.entries.find((x) => x.id === id);
      if (e) await vaultCopy(e.username || '', '用户名');
      break;
    }
    case 'vault-copy-pass': {
      const e = S.vault.entries.find((x) => x.id === id);
      if (e) await vaultCopy(e.password || '', '密码');
      break;
    }
    case 'vault-copy-totp': {
      const t = S.vault.totp[id];
      if (t && t.code) await vaultCopy(t.code, '验证码');
      else toast('info', '验证码尚未生成', '稍候片刻再试');
      break;
    }
    case 'vault-fill':
      await vaultFillActive();
      break;
    case 'vault-view-security':
      S.vault.confirmRegen = false;
      S.vault.view = 'security';
      renderVault();
      break;
    case 'vault-change-password':
      await vaultChangePassword();
      break;
    case 'vault-regen-recovery':
      if (!S.vault.confirmRegen) {
        S.vault.confirmRegen = true;
        renderVault();
      } else {
        await vaultRegenerateRecovery();
      }
      break;
    case 'vault-regen-cancel':
      S.vault.confirmRegen = false;
      renderVault();
      break;
    case 'sync-test': {
      const f = syncFormValues();
      await syncRun(
        () => invoke('sync_test_connection', { baseUrl: f.baseUrl, username: f.username, password: f.davPassword }),
        '连接成功，账号与应用密码可用'
      );
      break;
    }
    case 'sync-configure': {
      const f = syncFormValues();
      await syncRun(() => invoke('sync_configure', f), '同步已开启并完成首次同步', {
        resetDraft: true,
        syncingMsg: '配置已保存，同步正在进行中…',
      });
      break;
    }
    case 'sync-unlock': {
      const f = syncFormValues();
      await syncRun(
        () => invoke('sync_unlock', { masterPassword: f.masterPassword }),
        '同步已开启，此后自动同步',
        { resetDraft: true, syncingMsg: '同步已开启，正在同步中…' }
      );
      break;
    }
    case 'sync-now':
      await syncRun(() => invoke('sync_now'), '同步完成', {
        syncingMsg: '同步正在进行中…',
      });
      break;
    case 'sync-lock':
      await syncRun(() => invoke('sync_lock'), '同步已暂停，本机免密已清除', {
        resetDraft: true,
      });
      break;
    case 'vault-os-enable':
      await vaultOsToggle(true);
      break;
    case 'vault-os-disable':
      await vaultOsToggle(false);
      break;
    case 'vault-view-transfer':
      S.vault.importResult = null;
      S.vault.exportPath = '';
      S.vault.view = 'transfer';
      renderVault();
      break;
    case 'vault-import-clear':
      S.vault.importFile = null;
      S.vault.importResult = null;
      renderVault();
      break;
    case 'vault-import-start':
      await vaultImportStart();
      break;
    case 'vault-export':
      await vaultExport();
      break;
    case 'vault-copy-export-path':
      await vaultCopy(S.vault.exportPath, '导出路径');
      break;
    default:
      break;
  }
}

document.addEventListener('click', (e) => {
  const closer = e.target.closest('[data-close-overlay]');
  if (closer) {
    if (S.overlay === 'permission') answerPermission(false);
    else if (S.overlay === 'vault' && S.vault.recoveryCode) {
      // 恢复码只展示一次，必须确认保存后才能离开。
      toast('warn', '请先保存恢复码', '点击「我已妥善保存」后即可继续');
    } else closeOverlay();
    return;
  }
  if (e.target.closest('input, select, textarea')) return;
  const el = e.target.closest('[data-action]');
  if (!el) {
    if (S.wsMenuOpen && !e.target.closest('.ws-switch')) {
      S.wsMenuOpen = false;
      renderSidebar();
    }
    return;
  }
  handleAction(el.dataset.action, el, e);
});

/* The user completes the default-browser switch inside the system settings app;
 * re-read the OS state when the Pinea window comes back to the foreground. */
window.addEventListener('focus', () => {
  if (S.overlay === 'settings') refreshDefaultBrowser();
});

document.addEventListener('mousedown', (e) => {
  if (S.overlay === 'omnibox' && e.target.closest('.omni-panel')) {
    e.preventDefault();
    return;
  }
  if (S.overlay === 'omnibox' && !e.target.closest('.omnibox') && !e.target.closest('.omni-panel')) {
    closeOverlay();
  }
  if (S.wsMenuOpen && !e.target.closest('.ws-switch')) {
    S.wsMenuOpen = false;
    renderSidebar();
  }
  if (!e.target.closest('.ctx-menu') && !e.target.closest('.hover-card')) closeCtxMenu();
  // 悬停卡片会盖住上下相邻的标签行：除了卡片自己的「恢复」按钮，按哪里都先收起，
  // 否则先前的点击会被卡片吃掉（鼠标从行移到卡片上时 mouseout 不会触发）。
  if (!e.target.closest('.hover-card [data-hc-open]')) hideHoverCard();
});

// 鼠标离开外壳（移进页面 webview）时不一定有 mouseout，卡片必须主动收起；
// 侧栏滚动后卡片位置也会失准，一并收起。
document.addEventListener('mouseleave', hideHoverCard);
document.addEventListener('scroll', hideHoverCard, true);
window.addEventListener('blur', hideHoverCard);

document.addEventListener('contextmenu', (e) => {
  const el = e.target.closest('[data-ctx="tab"]');
  if (el) {
    e.preventDefault();
    openTabMenu(e.clientX, e.clientY, el.dataset.id);
    return;
  }
  const grp = e.target.closest('[data-ctx="group"]');
  if (grp) {
    e.preventDefault();
    openGroupMenu(e.clientX, e.clientY, grp.dataset.groupId);
    return;
  }
  if (e.target.closest('.sidebar')) e.preventDefault();
});

document.addEventListener('mouseover', (e) => {
  const row = e.target.closest('.tab-row.state-cold:not(.folder), .tab-row.state-archived:not(.folder)');
  if (!row) {
    // 指针移到了非冷标签区域（顶栏、空白处，或从页面 webview 里回到侧栏）：
    // 卡片该收了。走宽限期而不是立刻删，避免「从行移向卡片」的途中闪没。
    if ($('.hover-card') && !e.target.closest('.hover-card')) scheduleHoverHide();
    return;
  }
  // 预加载与悬停卡片各自计时：预加载更早（约 300ms），卡片仍在 380ms 后弹出。
  schedulePreload(row.dataset.id);
  // 卡片已打开时忽略路过的行：否则鼠标移向卡片途中会不断替换卡片内容，
  // 导致正在接近的按钮在点击前消失。卡片收起后再按停留行重新弹出。
  if ($('.hover-card')) return;
  scheduleHoverShow(row.dataset.id);
});
document.addEventListener('mouseout', (e) => {
  const row = e.target.closest
    ? e.target.closest('.tab-row.state-cold:not(.folder), .tab-row.state-archived:not(.folder)')
    : null;
  if (!row) return;
  const related = e.relatedTarget;
  if (related && (row.contains(related) || (related.closest && related.closest('.hover-card')))) return;
  clearTimeout(hoverTimer);
  clearTimeout(preloadTimer);
  preloadRowId = null;
  // 给鼠标留出从行移到卡片的时间，否则卡片里的按钮永远点不到。
  clearTimeout(hoverHideTimer);
  hoverHideTimer = setTimeout(hideHoverCardThenResume, 420);
});

/* Chrome 书签 HTML 文件（设置页的「选择文件」） */
document.addEventListener('change', (e) => {
  const t = e.target;
  if (!t) return;
  if (t.id === 'bm-file-input') {
    const file = t.files && t.files[0];
    t.value = '';
    if (file) importBookmarkFile(file);
    return;
  }
  // 密码保险库：自动锁定、导入文件、生成器字符集
  if (t.id === 'set-vault-autolock') {
    vaultSetAutoLock(t.value);
    return;
  }
  if (t.id === 'vault-import-file') {
    const file = t.files && t.files[0];
    t.value = '';
    if (file) readVaultImportFile(file);
    return;
  }
  if (t.dataset && t.dataset.genOpt) {
    if (!S.vault.gen) return;
    S.vault.gen[t.dataset.genOpt] = !!t.checked;
    scheduleVaultGenerate();
  }
});

/* inline inputs */
document.addEventListener('focusout', (e) => {
  const t = e.target;
  if (t.matches && t.matches('[data-rename-group]')) {
    const gid = t.dataset.renameGroup;
    const name = t.value.trim();
    if (S.renamingGroup === gid) {
      S.renamingGroup = null;
      if (name) runCmd('rename_group', { id: gid, name });
      else renderSidebar();
    }
  }
});

document.addEventListener('input', (e) => {
  const t = e.target;
  if (!t) return;
  if (t.id === 'wl-input') S.wlDraft = t.value;
  else if (t.id === 'hist-input') {
    const v = t.value;
    clearTimeout(histSearchTimer);
    histSearchTimer = setTimeout(() => {
      S.history.query = v;
      loadHistory(true);
    }, 160);
  } else if (t.id === 'vault-search') {
    S.vault.query = t.value;
    const list = $('#vault-list');
    if (list) list.innerHTML = vaultListItemsHtml();
  } else if (t.dataset && t.dataset.vaultField) {
    if (S.vault.draft) S.vault.draft[t.dataset.vaultField] = t.value;
  } else if (t.id === 'vault-gen-length') {
    S.vault.gen.length = Math.max(8, Math.min(64, Number(t.value) || 20));
    const len = $('#vault-gen-len');
    if (len) len.textContent = String(S.vault.gen.length);
    scheduleVaultGenerate();
  } else if (t.id === 'sync-base-url' || t.id === 'sync-username' || t.id === 'sync-dav-password' || t.id === 'sync-master-password' || t.id === 'sync-recovery-code') {
    const d = syncEnsureDraft(S.sync.status || {});
    const key = {
      'sync-base-url': 'baseUrl',
      'sync-username': 'username',
      'sync-dav-password': 'davPassword',
      'sync-master-password': 'masterPassword',
      'sync-recovery-code': 'recoveryCode',
    }[t.id];
    d[key] = t.value;
    d.dirty = true;
  }
});

document.addEventListener('change', (e) => {
  const t = e.target;
  if (t.id === 'clean-scope') S.dataClean.scope = t.value;
  else if (t.dataset && t.dataset.clean) {
    S.dataClean[t.dataset.clean] = !!t.checked;
    const warn = $('#clean-warn');
    if (warn) warn.innerHTML = dataCleanNoteHtml();
  } else if (t.id === 'set-warm') updateSettings({ warmMin: +t.value });
  else if (t.id === 'set-cold') updateSettings({ coldMin: +t.value });
  else if (t.id === 'set-cache') updateSettings({ cacheQuotaMb: +t.value });
  else if (t.id === 'set-engine') updateSettings({ searchEngine: t.value });
  else if (t.id === 'set-history-days') updateSettings({ historyDays: +t.value });
  else if (t.id === 'sync-preset') {
    const preset = SYNC_PRESETS.find(([k]) => k === t.value);
    const d = syncEnsureDraft(S.sync.status || {});
    d.preset = t.value;
    d.dirty = true;
    const urlEl = document.getElementById('sync-base-url');
    if (preset && preset[2]) {
      d.baseUrl = preset[2];
      if (urlEl) urlEl.value = preset[2];
    }
  } else if (t.id === 'sync-history') {
    const d = syncEnsureDraft(S.sync.status || {});
    d.historyEnabled = t.value === '1';
    d.dirty = true;
    invoke('sync_set_history', { enabled: t.value === '1' })
      .then(() => refreshSyncStatus())
      .catch(() => {});
  } else if (t.id === 'set-adblock') updateSettings({ adblockEnabled: t.value === '1' });
  else if (t.id === 'set-download-ask') updateSettings({ downloadAsk: t.value === '1' });
  else if (t.id === 'set-adblock-allow') {
    updateSettings({ adblockAllowlist: t.value.split(/\s+/).map((x) => x.trim()).filter(Boolean) });
  }
});

document.addEventListener('keydown', (e) => {
  const t = e.target;
  if (t && t.matches) {
    if (t.dataset && t.dataset.enter && e.key === 'Enter' && !e.isComposing) {
      e.preventDefault();
      handleAction(t.dataset.enter, t, e);
      return;
    }
    if (t.matches('[data-rename-group]')) {
      if (e.key === 'Enter') {
        e.preventDefault();
        t.blur();
      } else if (e.key === 'Escape') {
        e.preventDefault();
        S.renamingGroup = null;
        t.value = '';
        t.blur();
        renderSidebar();
      }
      return;
    }
    if (t.matches('[data-new-ws]')) {
      if (e.key === 'Enter' && !e.isComposing) {
        e.preventDefault();
        const name = t.value.trim();
        S.wsCreating = false;
        S.wsMenuOpen = false;
        if (name) runCmd('create_workspace', { name });
        else renderSidebar();
      } else if (e.key === 'Escape') {
        e.preventDefault();
        S.wsCreating = false;
        renderSidebar();
      }
      return;
    }
    if (t.id === 'wl-input' && e.key === 'Enter' && !e.isComposing) {
      e.preventDefault();
      addWhitelist();
      return;
    }
  }

  if (e.key === 'Escape') {
    if (S.overlay) {
      e.preventDefault();
      if (S.overlay === 'permission') answerPermission(false);
      else if (S.overlay === 'vault') {
        if (S.vault.recoveryCode) {
          toast('warn', '请先保存恢复码', '点击「我已妥善保存」后即可继续');
        } else if (S.vault.status && S.vault.status.unlocked && S.vault.view !== 'list') {
          vaultBack();
        } else closeOverlay();
      } else closeOverlay();
      return;
    }
    if (ctxRoot.innerHTML) {
      closeCtxMenu();
      return;
    }
    if (S.wsMenuOpen) {
      S.wsMenuOpen = false;
      renderSidebar();
      return;
    }
    if (S.find.open) {
      e.preventDefault();
      closeFind();
      return;
    }
    return;
  }

  if (S.overlay === 'tabs') {
    const n = S.tabItems.length;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      if (n) {
        S.tabSel = (S.tabSel + (e.key === 'ArrowDown' ? 1 : -1) + n) % n;
        updateTabsSel();
      }
      return;
    }
    if (e.key === 'Enter' && !e.isComposing) {
      e.preventDefault();
      const it = S.tabItems[S.tabSel];
      if (it) activateTab(it.id);
      return;
    }
    if (e.key === 'Delete' || e.key === 'Backspace') {
      e.preventDefault();
      const it = S.tabItems[S.tabSel];
      if (it) closeTab(it.id);
      return;
    }
  }

  // IME composition owns the keyboard (candidate window); do not resolve
  // shortcuts from composing key events on either platform.
  if (e.isComposing || e.keyCode === 229) return;

  // Windows / Linux: WebView2 does not hand accelerator keys to the native
  // menu loop while its webview has focus, so shortcuts are matched in JS and
  // routed through the same action ids as the menu handler (see shortcuts.js).
  if (!IS_MAC) {
    const active = activeNode();
    const act = window.__qzShortcutAction ? window.__qzShortcutAction(e) : null;
    if (act) {
      e.preventDefault();
      if (act === 'close_tab' && e.repeat) return;
      const local = {
        new_tab: () => newTabFromShell(),
        new_incognito: () => runCmd('open_incognito', {}),
        close_tab: () => (active ? closeTab(active.id) : null),
        focus_address: () => focusOmni(false),
        quick_find: () => focusOmni(true),
        find: () => openFind(),
        downloads: () => openOverlay('downloads'),
        history: () => (S.overlay === 'history' ? closeOverlay() : openHistory()),
        toggle_sidebar: () => toggleSidebar(),
        reload: () => (active ? runCmd('reload', { id: active.id }) : null),
        back: () => (active ? runCmd('go_back', { id: active.id }) : null),
        forward: () => (active ? runCmd('go_forward', { id: active.id }) : null),
        next_tab: () => cycleTab(1),
        prev_tab: () => cycleTab(-1),
        zoom_in: () => applyZoom(0.1),
        zoom_out: () => applyZoom(-0.1),
        zoom_reset: () => applyZoom(0),
        ai_panel: () => toggleAiPanel(),
      };
      if (local[act]) local[act]();
      else invoke('menu_action', { id: act });
      return;
    }
  }
  if (S.overlay) return; // overlay inputs handle their own keys
  if (t && t.closest && t.closest('input, textarea, select')) return;

  const mod = IS_MAC ? e.metaKey : e.ctrlKey;
  const key = e.key.toLowerCase();
  const active = activeNode();
  if (e.ctrlKey && e.key === 'Tab') {
    e.preventDefault();
    cycleTab(e.shiftKey ? -1 : 1);
  } else if (mod && e.shiftKey && (e.code === 'BracketRight' || e.code === 'BracketLeft')) {
    e.preventDefault();
    cycleTab(e.code === 'BracketRight' ? 1 : -1);
  } else if (mod && e.shiftKey && key === 'n') {
    e.preventDefault();
    runCmd('open_incognito', {});
  } else if (mod && key === 'k') {
    e.preventDefault();
    focusOmni(true);
  } else if (mod && key === 'l') {
    e.preventDefault();
    focusOmni(true);
  } else if (mod && key === 't') {
    e.preventDefault();
    newTabFromShell();
  } else if (mod && key === 'w') {
    e.preventDefault();
    if (active) closeTab(active.id);
  } else if (mod && key === 'r') {
    e.preventDefault();
    if (active) runCmd('reload', { id: active.id });
  } else if (mod && key === 'f') {
    e.preventDefault();
    openFind();
  } else if (mod && key === 'b') {
    e.preventDefault();
    toggleSidebar();
  } else if (mod && key === 'j') {
    e.preventDefault();
    openOverlay('downloads');
  } else if (mod && e.key === '[') {
    e.preventDefault();
    if (active) runCmd('go_back', { id: active.id });
  } else if (mod && e.key === ']') {
    e.preventDefault();
    if (active) runCmd('go_forward', { id: active.id });
  } else if (mod && (e.key === '=' || e.key === '+')) {
    e.preventDefault();
    applyZoom(0.1);
  } else if (mod && e.key === '-') {
    e.preventDefault();
    applyZoom(-0.1);
  } else if (mod && e.key === '0') {
    e.preventDefault();
    applyZoom(0);
  }
});

/* drag & drop between groups */
document.addEventListener('dragstart', (e) => {
  const row = e.target.closest ? e.target.closest('.tab-row') : null;
  if (!row) return;
  const node = findNode(row.dataset.id);
  if (node && node.incognito) {
    e.preventDefault();
    return;
  }
  S.dragId = row.dataset.id;
  row.classList.add('dragging');
  e.dataTransfer.effectAllowed = 'move';
  try {
    e.dataTransfer.setData('text/plain', row.dataset.id);
  } catch (err) {}
});

document.addEventListener('dragend', () => {
  S.dragId = null;
  $$('.dragging, .drop-child, .drop-target').forEach((el) => el.classList.remove('dragging', 'drop-child', 'drop-target'));
});

document.addEventListener('dragover', (e) => {
  if (!S.dragId) return;
  const group = e.target.closest ? e.target.closest('.group') : null;
  if (!group) return;
  const row = e.target.closest('.tab-row');
  if (row && row.dataset.id === S.dragId) return;
  e.preventDefault();
  e.dataTransfer.dropEffect = 'move';
  $$('.drop-child, .drop-target').forEach((el) => el.classList.remove('drop-child', 'drop-target'));
  const target = row ? findNode(row.dataset.id) : null;
  if (row && (!target || target.kind !== 'folder')) row.classList.add('drop-child');
  else group.classList.add('drop-target');
});

document.addEventListener('drop', (e) => {
  if (!S.dragId) return;
  const group = e.target.closest ? e.target.closest('.group') : null;
  if (!group) return;
  e.preventDefault();
  const dragId = S.dragId;
  const row = e.target.closest('.tab-row');
  const gid = group.dataset.groupId;
  $$('.dragging, .drop-child, .drop-target').forEach((el) => el.classList.remove('dragging', 'drop-child', 'drop-target'));
  S.dragId = null;
  if (row && row.dataset.id !== dragId) {
    const target = findNode(row.dataset.id);
    // 书签目录目前只做展示：拖到目录行时落到该分组，不建立父子关系。
    if (target && target.kind === 'folder') runCmd('move_tab', { id: dragId, groupId: gid });
    else runCmd('move_tab', { id: dragId, groupId: row.dataset.groupId || gid, parentId: row.dataset.id });
  } else {
    runCmd('move_tab', { id: dragId, groupId: gid });
  }
});

/* menu / native commands */
async function handleUiCommand(cmd) {
  if (cmd === 'focus-address') {
    if (S.overlay && S.overlay !== 'omnibox') await closeOverlay();
    focusOmni(false);
  } else if (cmd === 'quick-find') {
    if (S.overlay && S.overlay !== 'omnibox') await closeOverlay();
    focusOmni(true);
  } else if (cmd === 'find') {
    if (S.overlay) await closeOverlay();
    openFind();
  } else if (cmd === 'budget') {
    if (S.overlay === 'budget') await closeOverlay();
    else openOverlay('budget');
  } else if (cmd === 'ai') {
    if (S.overlay === 'ai') await closeOverlay();
    else openOverlay('ai');
  } else if (cmd === 'ai-panel') {
    await toggleAiPanel();
  } else if (cmd === 'downloads') {
    if (S.overlay === 'downloads') await closeOverlay();
    else openOverlay('downloads');
  } else if (cmd === 'history') {
    if (S.overlay === 'history') await closeOverlay();
    else openHistory();
  }
}

/* ------------------------------------------------------------------ */
/* Boot                                                                */
/* ------------------------------------------------------------------ */
// Report the runtime's native UA / Client Hints metadata once on boot. On
// Windows the shell uses it to drop WebView2's extra brand token from tab
// webviews' Client Hints (see src/rust/shell/webview.rs `ua_hints`); the UA
// string, versions and every other field stay exactly what the engine
// reports. Other platforms ignore the report.
async function reportUaHints() {
  try {
    const d = navigator.userAgentData;
    if (!d || typeof d.getHighEntropyValues !== 'function') return;
    const hi = await d.getHighEntropyValues([
      'fullVersionList',
      'platformVersion',
      'architecture',
      'bitness',
      'model',
      'wow64',
      'uaFullVersion',
    ]);
    await invoke('report_ua_hints', {
      ua: navigator.userAgent,
      brands: d.brands || [],
      fullVersion: hi.uaFullVersion || '',
      fullVersionList: hi.fullVersionList || [],
      platform: d.platform || '',
      platformVersion: hi.platformVersion || '',
      architecture: hi.architecture || '',
      bitness: hi.bitness || '',
      model: hi.model || '',
      mobile: !!d.mobile,
      wow64: !!hi.wow64,
    });
  } catch (e) {
    // Best effort: without it, tabs keep the engine's native hints.
  }
}

async function boot() {
  document.body.classList.toggle('mac', IS_MAC);
  initTopbar();
  initWindowChrome();
  await reportUaHints();

  await listen('state-changed', (e) => setSnapshot(e.payload));
  await listen('budget', (e) => {
    if (!S.snap) return;
    S.snap.budget = e.payload;
    updateBudgetUI();
  });
  await listen('ui-command', (e) => handleUiCommand(e.payload));
  await listen('fullscreen-changed', (e) => document.body.classList.toggle('fullscreen', !!e.payload));
  await listen('toast', (e) => {
    const p = e.payload || {};
    toast(p.kind || 'info', p.title || '', p.text || '', p.actions);
  });
  await listen('download-progress', (e) => onDownloadProgress(e.payload || {}));
  await listen('update-status', (e) => setUpdateState(e.payload));
  await listen('permission-request', (e) => enqueuePermission(e.payload));
  await listen('permission-cancelled', (e) => {
    const tokens = new Set(Array.isArray(e.payload) ? e.payload : []);
    if (!tokens.size) return;
    S.permQueue = S.permQueue.filter((r) => !tokens.has(r.token));
    if (S.permCurrent && tokens.has(S.permCurrent.token)) {
      S.permCurrent = null;
      if (S.overlay === 'permission') showNextPermission();
    }
  });
  await listen('vault-changed', (e) => applyVaultStatus(e.payload));
  await listen('vault-locked', () => {
    stopVaultTimer();
    if (!S.vault.status || S.vault.status.unlocked) refreshVaultStatus();
  });
  await listen('vault-unlock-request', (e) => {
    onVaultUnlockRequest(e.payload).catch(() => {});
  });
  await listen('ai-stream', (e) => onAiStream(e.payload));
  await listen('agent-step', (e) => onAgentStep(e.payload));
  await listen('agent-confirm', (e) => onAgentConfirm(e.payload));
  await listen('agent-state', (e) => onAgentState(e.payload));
  await listen('agent-tabs', (e) => onAgentTabs(e.payload));
  await listen('ai-action', async (e) => {
    const p = e.payload || {};
    if (!p.action || !p.text) return;
    await openAiPanel();
    await runAiSelectionAction(p.action, p.text);
  });

  try {
    // Apply the persisted font-size tier to the shell before first paint so
    // page-webview bounds computed by Rust and the scaled UI stay in sync.
    await invoke('sync_shell_zoom');
    const snap = await invoke('get_snapshot');
    setSnapshot(snap);
  } catch (e) {
    console.error('snapshot failed', e);
  }

  // 首屏渲染完再提醒，避免在窗口还没出现时弹窗。
  setTimeout(maybePromptDefaultBrowser, 700);

  // 更新检查：先恢复「已下载待重启」的角标，再静默检查一次；之后每天 14:00 再查。
  try {
    setUpdateState(await invoke('update_status'));
  } catch (e) {
    // 取不到状态就不显示角标，等首次检查完成后由 update-status 事件补齐。
  }
  setTimeout(() => checkForUpdate(false), 8000);
  scheduleDailyUpdateCheck();
}

boot();
