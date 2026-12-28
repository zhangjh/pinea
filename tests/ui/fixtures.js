/* Snapshot fixtures shaped like the Rust `Snapshot` serialization. */

const NOW = 1_800_000_000_000;

function node(over = {}) {
  const url = over.url || 'https://example.com/';
  let domain = over.domain;
  if (!domain) {
    try {
      domain = new URL(url).hostname;
    } catch (e) {
      domain = '';
    }
  }
  return {
    id: 'n1',
    workspace_id: 'ws1',
    group_id: 'g-inbox',
    parent_id: null,
    kind: 'tab',
    collapsed: false,
    url,
    title: 'Example Domain',
    domain,
    favicon: '',
    state: 'live',
    pinned: false,
    retained: false,
    zoom: 1.0,
    created_at: NOW - 600_000,
    accessed_at: NOW - 60_000,
    archived_at: null,
    visit_count: 1,
    loading: false,
    can_back: false,
    can_forward: false,
    path: '工作 / 默认分组',
    incognito: false,
    ...over,
  };
}

function makeSnapshot(over = {}) {
  const n1 = node({
    id: 'n1',
    title: 'Example Domain',
    url: 'https://example.com/',
    state: 'live',
    can_back: true,
    accessed_at: NOW - 10_000,
  });
  const n2 = node({
    id: 'n2',
    title: 'Mozilla 开发者网络',
    url: 'https://developer.mozilla.org/',
    state: 'warm',
    accessed_at: NOW - 120_000,
  });
  const n3 = node({
    id: 'n3',
    title: '维基百科',
    url: 'https://zh.wikipedia.org/wiki/浏览器',
    state: 'cold',
    accessed_at: NOW - 900_000,
  });
  const n4 = node({
    id: 'n4',
    group_id: 'g-research',
    title: 'Rust 程序设计语言',
    url: 'https://www.rust-lang.org/',
    state: 'live',
    path: '工作 / 研究',
    accessed_at: NOW - 300_000,
  });
  const n5 = node({
    id: 'n5',
    group_id: 'g-archive',
    title: '已收藏文章',
    url: 'https://blog.example.org/post',
    state: 'archived',
    retained: true,
    archived_at: NOW - 86_400_000,
    path: '工作 / 已归档',
    accessed_at: NOW - 86_400_000,
  });
  const p1 = node({
    id: 'p1',
    title: 'GitHub',
    url: 'https://github.com/',
    state: 'live',
    pinned: true,
    accessed_at: NOW - 200_000,
  });

  const base = {
    workspaces: [
      { id: 'ws1', name: '工作', color: 'pine', isolated: false, sort: 0, incognito: false },
      { id: 'ws2', name: '生活', color: 'moss', isolated: false, sort: 1, incognito: false },
    ],
    active_workspace: 'ws1',
    groups: [
      { id: 'g-inbox', workspace_id: 'ws1', name: '默认分组', kind: 'inbox', collapsed: false, nodes: [n1, n2, n3] },
      { id: 'g-research', workspace_id: 'ws1', name: '研究', kind: 'custom', collapsed: false, nodes: [n4] },
      { id: 'g-archive', workspace_id: 'ws1', name: '已归档', kind: 'archive', collapsed: true, nodes: [n5] },
    ],
    pinned: [p1],
    active_tab: 'n1',
    settings: {
      loaded_cap: 7,
      warm_min: 3,
      cold_min: 15,
      cache_quota_mb: 1024,
      whitelist: ['github.com'],
      search_engine: 'bing',
      sidebar_collapsed: false,
      history_days: 180,
      font_size: 'standard',
      download_dir: 'C:\\Users\\me\\Downloads\\Pinea',
      download_dir_custom: false,
      download_ask: false,
    },
    budget: {
      total_mb: 512,
      self_mb: 200,
      engine_mb: 100,
      app_mb: 120,
      tab_mb: 392,
      child_count: 6,
      app_proc_count: 5,
      tab_proc_count: 2,
      cpu_percent: 3.2,
      memory_budget_mb: 3072,
      loaded: 4,
      live: 3,
      warm: 1,
      cold: 1,
      archived: 1,
      cap: 7,
      warm_min: 3,
      cold_min: 15,
      warm_supported: true,
      restore_grace_min: 10,
      cache_quota_mb: 1024,
      cache_mb: 412,
      cache_supported: true,
      cache_cleared_at: NOW - 600_000,
      cache_checked_at: NOW - 30_000,
      reclaim_lag: false,
      loaded_tabs: [
        { id: 'n1', title: 'Example Domain', domain: 'example.com', state: 'live', idle_secs: 0, root: true, root_reason: '当前标签', is_active: true, incognito: false },
        { id: 'n2', title: 'Mozilla 开发者网络', domain: 'developer.mozilla.org', state: 'warm', idle_secs: 145, root: false, root_reason: null, is_active: false, incognito: false },
        { id: 'p1', title: 'GitHub', domain: 'github.com', state: 'live', idle_secs: 30, root: true, root_reason: '固定标签', is_active: false, incognito: false },
        { id: 'n4', title: 'Rust 程序设计语言', domain: 'www.rust-lang.org', state: 'live', idle_secs: 12, root: false, root_reason: null, is_active: false, incognito: false },
      ],
      group_mem: [
        { id: 'g-inbox', name: '默认分组', kind: 'inbox', tabs: 4, loaded: 3, est_mb: 294, incognito: false },
        { id: 'g-research', name: '研究', kind: 'custom', tabs: 1, loaded: 1, est_mb: 98, incognito: false },
      ],
    },
    downloads: [
      {
        id: 1,
        url: 'https://example.com/setup.exe',
        filename: 'setup.exe',
        path: 'C:\\Users\\me\\Downloads\\Pinea\\setup.exe',
        state: 'done',
        created_at: NOW - 3_600_000,
        risk: 'high',
        risk_reason: '可执行文件或安装包，打开前请确认来源',
      },
      {
        id: 2,
        url: 'https://example.com/report.docm',
        filename: 'report.docm',
        path: 'C:\\Users\\me\\Downloads\\Pinea\\report.docm',
        state: 'done',
        created_at: NOW - 7_200_000,
        risk: 'caution',
        risk_reason: '启用宏的 Office 文档，打开前请确认来源',
      },
      {
        id: 3,
        url: 'https://example.com/manual.pdf',
        filename: 'manual.pdf',
        path: 'C:\\Users\\me\\Downloads\\Pinea\\manual.pdf',
        state: 'done',
        created_at: NOW - 9_000_000,
        risk: '',
        risk_reason: '',
      },
    ],
    closed_tabs: [
      { id: 11, url: 'https://news.example.com/a', title: '旧闻', domain: 'news.example.com', closed_at: NOW - 600_000 },
    ],
    platform: 'windows',
    version: '1.0.2',
    engine: 'WebView2 · Chromium 131.0.2903.112',
    counts: { live: 3, warm: 1, cold: 1, archived: 1 },
    incognito_active: false,
  };
  return { ...base, ...over };
}

/** Snapshot with no open tabs (start page). */
function emptySnapshot(over = {}) {
  const s = makeSnapshot();
  return {
    ...s,
    groups: s.groups.map((g) => ({ ...g, nodes: [] })),
    pinned: [],
    active_tab: null,
    closed_tabs: [],
    budget: { ...s.budget, loaded: 0, live: 0, warm: 0, cold: 0, archived: 0, loaded_tabs: [], group_mem: [] },
    counts: { live: 0, warm: 0, cold: 0, archived: 0 },
    ...over,
  };
}

/** Snapshot inside the incognito workspace with one private tab. */
function incognitoSnapshot(over = {}) {
  const s = makeSnapshot();
  const p1 = node({
    id: 'p_one',
    workspace_id: '__incognito__',
    group_id: '__incognito_group__',
    title: 'Private Page',
    url: 'https://example.com/private',
    state: 'live',
    path: '无痕 / 无痕标签',
    incognito: true,
    accessed_at: NOW - 5_000,
  });
  return {
    ...s,
    workspaces: [
      ...s.workspaces,
      { id: '__incognito__', name: '无痕', color: 'slate', isolated: true, sort: 999, incognito: true },
    ],
    active_workspace: '__incognito__',
    groups: [
      { id: '__incognito_group__', workspace_id: '__incognito__', name: '无痕标签', kind: 'incognito', collapsed: false, nodes: [p1] },
    ],
    pinned: [],
    active_tab: 'p_one',
    downloads: [
      {
        id: -1,
        url: 'https://example.com/file.pdf',
        filename: 'file.pdf',
        path: '/tmp/file.pdf',
        state: 'done',
        created_at: NOW - 60_000,
        risk: '',
        risk_reason: '',
      },
    ],
    closed_tabs: [],
    budget: {
      ...s.budget,
      loaded: 1,
      live: 1,
      warm: 0,
      cold: 0,
      archived: 0,
      loaded_tabs: [
        { id: 'p_one', title: 'Private Page', domain: 'example.com', state: 'live', idle_secs: 0, root: true, root_reason: '当前标签', is_active: true, incognito: true },
      ],
      group_mem: [
        { id: '__incognito_group__', name: '无痕标签', kind: 'incognito', tabs: 1, loaded: 1, est_mb: 392, incognito: true },
      ],
    },
    counts: { live: 1, warm: 0, cold: 0, archived: 0 },
    incognito_active: true,
    ...over,
  };
}

module.exports = { NOW, node, makeSnapshot, emptySnapshot, incognitoSnapshot };
