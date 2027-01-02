/* Shared Playwright helpers: mock __PINEA__ bridge + boot utilities. */
const { expect } = require('@playwright/test');
const { makeSnapshot, emptySnapshot, incognitoSnapshot, node, NOW } = require('./fixtures');

/** Inject a stateful fake __PINEA__ bridge before app.js executes. */
function installMock(page, snapshot, opts = {}) {
  return page.addInitScript(
    ({ snapshot, opts }) => {
      const clone = (v) => (v === undefined ? undefined : JSON.parse(JSON.stringify(v)));
      const state = {
        snapshot: clone(snapshot),
        calls: [],
        listeners: {},
        history: clone(opts.history || []),
        search: clone(opts.search || { tabs: [], history: [] }),
        find: clone(opts.find || { count: 0, index: -1 }),
        defaultBrowser: clone(
          opts.defaultBrowser || { supported: true, isDefault: false, registered: false }
        ),
        defaultBrowserNag: !!opts.defaultBrowserNag,
        chromeImport: clone(
          opts.chromeImport || { found: true, profiles: 2, bookmarks: 42, roots: [] }
        ),
        chromeReport: clone(
          opts.chromeReport || {
            profiles: 2,
            bookmarks: 10,
            skipped_bookmarks: 2,
            history: 120,
            skipped_history: 8,
            warnings: [],
          }
        ),
        bookmarkReport: clone(opts.bookmarkReport || null),
        vault: (() => {
          const v = clone(opts.vault || {});
          const entries = clone(v.entries || []);
          return {
            available: v.available !== false,
            initialized: !!v.initialized,
            unlocked: !!v.unlocked,
            os_unlock: !!v.os_unlock,
            os_backend: v.os_backend || '',
            platform_os: v.platform_os !== undefined ? v.platform_os : 'keychain',
            has_recovery: v.has_recovery !== undefined ? v.has_recovery : !!v.initialized,
            auto_lock_minutes: v.auto_lock_minutes !== undefined ? v.auto_lock_minutes : 15,
            password: v.password || 'master-pass-1',
            recovery: v.recovery || 'AAAA-BBBB-CCCC-DDDD-EEEE-FFFF-GGGG-HHHH',
            retry_after_secs: v.retry_after_secs || 0,
            entries,
            exportPath: v.exportPath || '/Users/test/Downloads/pinea-vault-export-20261226-120000.json',
            fillCount: opts.vaultFillCount !== undefined ? opts.vaultFillCount : 2,
            seq: entries.length,
          };
        })(),
        vaultImportReport: clone(opts.vaultImportReport || null),
        sync: Object.assign(
          {
            configured: false, unlocked: false, auto_unlock: false, preset: '', base_url: '',
            username: '', device_id: 'dev-test', history_enabled: false,
            last_sync_at: 0, last_error: '', pending_events: 0,
            syncing: false, sync_phase: '',
          },
          clone(opts.sync || {})
        ),
        ai: Object.assign(
          {
            enabled: false,
            context_enabled: true,
            base_url: 'https://api.openai.com/v1',
            model: 'gpt-4o-mini',
            key_configured: false,
            key_backend: 'dpapi',
            key_error: '',
            window_days: 30,
            prompt_tokens: 0,
            completion_tokens: 0,
            calls: 0,
          },
          clone(opts.ai || {})
        ),
        aiPanelCalls: [],
        aiPageCtx: clone(
          opts.pageCtx || {
            url: 'https://example.com/',
            title: 'Example Domain',
            lang: 'zh-CN',
            blocks: [
              { id: 'p1', kind: 'h1', text: '示例条款' },
              { id: 'p2', kind: 'p', text: '自动续费条款：到期前 24 小时可取消，逾期按原价续费。' },
              { id: 'p3', kind: 'p', text: '违约金为订单金额的 20%。' },
            ],
            selection: '',
            truncated: false,
          }
        ),
        aiPageError: opts.aiPageError || '',
        aiPageTables: clone(opts.pageTables || []),
        aiPageChunks: clone(opts.aiPageChunks || null),
        lastReveal: null,
        lastTableExport: null,
        aiChunks: clone(opts.aiChunks || ['连接', '正常', '。']),
        aiUsage: clone(opts.aiUsage || { prompt_tokens: 12, completion_tokens: 5 }),
        aiError: opts.aiError || '',
        aiAgentError: opts.aiAgentError || '',
        agentTasks: clone(opts.agentTasks || []),
        agentTaskDetail: clone(opts.agentTaskDetail || null),
        agentTaskDetails: clone(opts.agentTaskDetails || {}),
        seq: 0,
        normalSnapshot: null,
      };
      const allNodes = () => {
        const s = state.snapshot;
        return [...s.groups.flatMap((g) => g.nodes), ...s.pinned];
      };
      const findNode = (id) => allNodes().find((n) => n.id === id) || null;
      const activeNode = () => (state.snapshot.active_tab ? findNode(state.snapshot.active_tab) : null);
      const recalcCounts = () => {
        const s = state.snapshot;
        const counts = { live: 0, warm: 0, cold: 0, archived: 0 };
        // 目录节点只是书签容器，与 Rust 侧一致地不计入标签状态。
        for (const n of allNodes()) if (n.kind !== 'folder') counts[n.state] = (counts[n.state] || 0) + 1;
        s.counts = counts;
      };
      const hostOf = (url) => {
        try {
          return new URL(url).hostname;
        } catch (e) {
          return '';
        }
      };
      // Mirror Rust's emit_state(): used by commands that only return a scalar.
      const pushState = () => {
        for (const cb of state.listeners['state-changed'] || []) cb({ payload: clone(state.snapshot) });
      };

      const handlers = {
        get_snapshot: () => clone(state.snapshot),
        sync_shell_zoom: () => null,
        set_overlay: () => null,
        new_tab: () => {
          state.snapshot.active_tab = null;
          return clone(state.snapshot);
        },
        activate_tab: ({ id }) => {
          state.snapshot.active_tab = id;
          const n = findNode(id);
          if (n) n.loading = false;
          return clone(state.snapshot);
        },
        open_archived: ({ id }) => {
          const n = findNode(id);
          if (n) {
            n.state = 'cold';
            if (n.group_id === 'g-archive') n.group_id = 'g-inbox';
          }
          state.snapshot.active_tab = id;
          recalcCounts();
          return clone(state.snapshot);
        },
        restore_archived: ({ id }) => {
          const n = findNode(id);
          if (n) {
            n.state = 'cold';
            if (n.group_id === 'g-archive') n.group_id = 'g-inbox';
          }
          recalcCounts();
          return clone(state.snapshot);
        },
        delete_node: ({ id }) => {
          const s = state.snapshot;
          // 目录节点删除时连带整棵子树，对齐 Rust 的递归删除。
          const ids = new Set([id]);
          let grew = true;
          while (grew) {
            grew = false;
            for (const n of allNodes()) {
              if (n.parent_id && ids.has(n.parent_id) && !ids.has(n.id)) {
                ids.add(n.id);
                grew = true;
              }
            }
          }
          s.pinned = s.pinned.filter((n) => !ids.has(n.id));
          for (const g of s.groups) g.nodes = g.nodes.filter((n) => !ids.has(n.id));
          if (ids.has(s.active_tab)) s.active_tab = null;
          recalcCounts();
          return clone(s);
        },
        toggle_folder: ({ id }) => {
          const n = findNode(id);
          if (n && n.kind === 'folder') n.collapsed = !n.collapsed;
          return clone(state.snapshot);
        },
        close_tab: ({ id }) => {
          const s = state.snapshot;
          let closed = null;
          for (const g of s.groups) {
            const i = g.nodes.findIndex((n) => n.id === id);
            if (i >= 0) closed = g.nodes.splice(i, 1)[0];
          }
          const pi = s.pinned.findIndex((n) => n.id === id);
          if (pi >= 0) {
            const removed = s.pinned.splice(pi, 1)[0];
            if (!closed) closed = removed;
          }
          if (closed && !closed.incognito) {
            s.closed_tabs.unshift({
              id: 100 + s.closed_tabs.length,
              url: closed.url,
              title: closed.title,
              domain: closed.domain,
              closed_at: Date.now(),
            });
          }
          recalcCounts();
          if (s.active_tab === id) {
            const next = allNodes()
              .filter((n) => n.state !== 'archived')
              .sort((a, b) => b.accessed_at - a.accessed_at)[0];
            s.active_tab = next ? next.id : null;
          }
          return clone(s);
        },
        navigate: ({ input }) => {
          // 对齐 Rust：主框架提交前不改 tab.url，只进入加载态（on_load_started
          // 才写 url）。地址栏在提交前显示用户输入的内容，见 app.js addressText。
          const n = activeNode();
          if (n && input) n.loading = true;
          return clone(state.snapshot);
        },
        open_url: ({ url }) => {
          const s = state.snapshot;
          let n = allNodes().find((x) => x.url === url);
          if (!n) {
            const id = `new-${++state.seq}`;
            n = {
              id,
              workspace_id: s.active_workspace,
              group_id: 'g-inbox',
              parent_id: null,
              kind: 'tab',
              collapsed: false,
              url,
              title: url,
              domain: hostOf(url),
              favicon: '',
              state: 'live',
              pinned: false,
              retained: false,
              zoom: 1,
              created_at: Date.now(),
              accessed_at: Date.now(),
              archived_at: null,
              visit_count: 1,
              loading: false,
              can_back: false,
              can_forward: false,
              path: '工作 / 默认分组',
            };
            const inbox = s.groups.find((g) => g.kind === 'inbox') || s.groups[0];
            inbox.nodes.push(n);
          }
          n.state = 'live';
          s.active_tab = n.id;
          recalcCounts();
          return clone(s);
        },
        set_sidebar: ({ collapsed }) => {
          state.snapshot.settings.sidebar_collapsed = !!collapsed;
          return clone(state.snapshot);
        },
        toggle_group: ({ id }) => {
          const g = state.snapshot.groups.find((x) => x.id === id);
          if (g) g.collapsed = !g.collapsed;
          return clone(state.snapshot);
        },
        create_group: ({ name }) => {
          const s = state.snapshot;
          const id = `g-${++state.seq}`;
          s.groups.push({ id, workspace_id: s.active_workspace, name, kind: 'custom', collapsed: false, nodes: [] });
          return clone(s);
        },
        rename_group: ({ id, name }) => {
          const g = state.snapshot.groups.find((x) => x.id === id);
          if (g) g.name = name;
          return clone(state.snapshot);
        },
        delete_group: ({ id }) => {
          const s = state.snapshot;
          const g = s.groups.find((x) => x.id === id);
          if (g) {
            const inbox = s.groups.find((x) => x.kind === 'inbox');
            for (const n of g.nodes) {
              if (inbox) {
                n.group_id = inbox.id;
                inbox.nodes.push(n);
              }
            }
            s.groups = s.groups.filter((x) => x.id !== id);
          }
          return clone(s);
        },
        archive_group: ({ id }) => {
          const s = state.snapshot;
          const g = s.groups.find((x) => x.id === id);
          const arch = s.groups.find((x) => x.kind === 'archive');
          if (g && arch) {
            for (const n of g.nodes) {
              n.state = 'archived';
              n.group_id = arch.id;
              arch.nodes.push(n);
            }
            g.nodes = [];
          }
          recalcCounts();
          return clone(s);
        },
        cold_group: ({ id }) => {
          const g = state.snapshot.groups.find((x) => x.id === id);
          if (g) for (const n of g.nodes) n.state = 'cold';
          recalcCounts();
          return clone(state.snapshot);
        },
        move_tab: ({ id, groupId, parentId }) => {
          const s = state.snapshot;
          const n = findNode(id);
          if (n) {
            for (const g of s.groups) g.nodes = g.nodes.filter((x) => x.id !== id);
            s.pinned = s.pinned.filter((x) => x.id !== id);
            const ng = s.groups.find((g) => g.id === groupId);
            if (ng) ng.nodes.push(n);
            n.group_id = groupId;
            n.parent_id = parentId || null;
          }
          return clone(s);
        },
        toggle_pin: ({ id }) => {
          const n = findNode(id);
          if (n) n.pinned = !n.pinned;
          return clone(state.snapshot);
        },
        toggle_retained: ({ id }) => {
          const n = findNode(id);
          if (n) n.retained = !n.retained;
          return clone(state.snapshot);
        },
        cold_tab: ({ id }) => {
          const n = findNode(id);
          if (n) n.state = 'cold';
          recalcCounts();
          return clone(state.snapshot);
        },
        open_incognito: () => {
          const s = state.snapshot;
          if (s.active_workspace !== '__incognito__') {
            state.normalSnapshot = clone(s);
          }
          if (!s.workspaces.some((w) => w.incognito)) {
            s.workspaces.push({ id: '__incognito__', name: '无痕', color: 'slate', isolated: true, sort: 999, incognito: true });
          }
          s.incognito_active = true;
          s.active_workspace = '__incognito__';
          s.groups = [
            { id: '__incognito_group__', workspace_id: '__incognito__', name: '无痕标签', kind: 'incognito', collapsed: false, nodes: [] },
          ];
          s.pinned = [];
          s.active_tab = null;
          s.closed_tabs = [];
          s.downloads = [];
          recalcCounts();
          return clone(s);
        },
        close_incognito: () => {
          const s = state.snapshot;
          s.workspaces = s.workspaces.filter((w) => !w.incognito);
          s.incognito_active = false;
          const back = state.normalSnapshot;
          if (back) {
            s.active_workspace = back.active_workspace;
            s.groups = clone(back.groups);
            s.pinned = clone(back.pinned);
            s.active_tab = back.active_tab;
            s.closed_tabs = clone(back.closed_tabs);
            s.downloads = clone(back.downloads);
            s.budget = clone(back.budget);
          } else {
            const first = s.workspaces[0];
            s.active_workspace = first ? first.id : s.active_workspace;
            s.groups = [
              { id: 'g-inbox', workspace_id: s.active_workspace, name: '默认分组', kind: 'inbox', collapsed: false, nodes: [] },
              { id: 'g-archive', workspace_id: s.active_workspace, name: '已归档', kind: 'archive', collapsed: true, nodes: [] },
            ];
            s.pinned = [];
            s.active_tab = null;
            s.closed_tabs = [];
            s.downloads = [];
            if (s.budget) {
              s.budget.loaded_tabs = (s.budget.loaded_tabs || []).filter((t) => !t.incognito);
              s.budget.loaded = s.budget.loaded_tabs.length;
              s.budget.live = s.budget.loaded_tabs.filter((t) => t.state === 'live').length;
              s.budget.warm = s.budget.loaded_tabs.filter((t) => t.state === 'warm').length;
            }
          }
          state.normalSnapshot = null;
          recalcCounts();
          return clone(s);
        },
        switch_workspace: ({ id }) => {
          state.snapshot.active_workspace = id;
          return clone(state.snapshot);
        },
        create_workspace: ({ name }) => {
          const s = state.snapshot;
          const id = `ws-${++state.seq}`;
          s.workspaces.push({ id, name, color: 'pine', isolated: false, sort: s.workspaces.length });
          s.active_workspace = id;
          recalcCounts();
          return clone(s);
        },
        delete_workspace: ({ id }) => {
          const s = state.snapshot;
          s.workspaces = s.workspaces.filter((w) => w.id !== id);
          if (s.active_workspace === id) s.active_workspace = s.workspaces[0] ? s.workspaces[0].id : '';
          return clone(s);
        },
        update_settings: ({ patch = {} }) => {
          const st = state.snapshot.settings;
          const b = state.snapshot.budget;
          if (patch.loadedCap != null) {
            const cap = Math.max(2, Math.min(24, patch.loadedCap));
            st.loaded_cap = cap;
            b.cap = cap;
          }
          if (patch.warmMin != null) {
            const v = Math.max(1, Math.min(120, patch.warmMin));
            st.warm_min = v;
            b.warm_min = v;
          }
          if (patch.coldMin != null) {
            const v = Math.max(2, Math.min(480, patch.coldMin));
            st.cold_min = v;
            b.cold_min = v;
          }
          if (patch.cacheQuotaMb != null) {
            st.cache_quota_mb = patch.cacheQuotaMb;
            b.cache_quota_mb = patch.cacheQuotaMb;
          }
          if (patch.searchEngine != null) st.search_engine = patch.searchEngine;
          if (patch.historyDays != null) st.history_days = patch.historyDays;
          if (patch.fontSize != null) st.font_size = patch.fontSize;
          if (patch.adblockEnabled != null) st.adblock_enabled = patch.adblockEnabled;
          if (patch.downloadAsk != null) st.download_ask = patch.downloadAsk;
          if (patch.downloadDir != null) {
            st.download_dir_custom = patch.downloadDir !== '';
            st.download_dir = patch.downloadDir || 'C:\\Users\\me\\Downloads\\Pinea';
          }
          if (patch.adblockAllowlist != null) st.adblock_allowlist = patch.adblockAllowlist;
          return clone(state.snapshot);
        },
        pick_download_dir: () => {
          const st = state.snapshot.settings;
          st.download_dir = 'D:\\Files\\Downloads';
          st.download_dir_custom = true;
          return clone(state.snapshot);
        },
        open_download: () => null,
        reveal_download: () => null,
        pause_download: () => null,
        resume_download: () => null,
        cancel_download: () => null,
        default_browser_status: () => clone(state.defaultBrowser),
        default_browser_nag: () => ({ show: !!state.defaultBrowserNag }),
        dismiss_default_browser_nag: () => {
          state.defaultBrowserNag = false;
          return null;
        },
        set_default_browser: () => {
          state.defaultBrowser = { supported: true, isDefault: false, registered: true };
          return clone(state.defaultBrowser);
        },
        add_whitelist: ({ domain }) => {
          const wl = state.snapshot.settings.whitelist;
          const d = String(domain || '').trim().toLowerCase();
          if (d && !wl.includes(d)) wl.push(d);
          return clone(state.snapshot);
        },
        remove_whitelist: ({ domain }) => {
          state.snapshot.settings.whitelist = state.snapshot.settings.whitelist.filter((d) => d !== domain);
          return clone(state.snapshot);
        },
        restore_closed: () => clone(state.snapshot),
        search: () => clone(state.search),
        history_list: ({ query = '', offset = 0, limit = 100 }) => {
          const q = String(query).trim().toLowerCase();
          const filtered = state.history.filter(
            (h) =>
              !q ||
              (h.title || '').toLowerCase().includes(q) ||
              (h.url || '').toLowerCase().includes(q) ||
              (h.domain || '').toLowerCase().includes(q)
          );
          return { items: clone(filtered.slice(offset, offset + limit)), total: filtered.length };
        },
        history_delete: ({ ids = [] }) => {
          state.history = state.history.filter((h) => !ids.includes(h.id));
          return null;
        },
        history_clear: () => {
          state.history = [];
          return null;
        },
        clear_browsing_data: ({ cache, siteData, history, agentTasks, sinceMs } = {}) => {
          const cutoff = sinceMs || 0;
          let historyDeleted = 0;
          let agentTasksDeleted = 0;
          if (history) {
            const before = state.history.length;
            state.history = sinceMs
              ? state.history.filter((h) => (h.visited_at || h.visitedAt || 0) < cutoff)
              : [];
            historyDeleted = before - state.history.length;
          }
          if (agentTasks) {
            const before = state.agentTasks.length;
            state.agentTasks = sinceMs
              ? state.agentTasks.filter((t) => (t.createdAt || 0) < cutoff)
              : [];
            agentTasksDeleted = before - state.agentTasks.length;
          }
          return clone(
            opts.clearReport || {
              engineSupported: true,
              engineDispatched: !!(cache || siteData),
              historyDeleted,
              agentTasksDeleted,
            }
          );
        },
        chrome_import_probe: () => clone(state.chromeImport),
        chrome_import_run: () => clone(state.chromeReport),
        chrome_import_html: ({ html }) => {
          state.lastBookmarkHtml = html;
          return clone(state.bookmarkReport || state.chromeReport);
        },
        open_full_disk_access: () => null,
        find_in_page: () => clone(state.find),
        clear_find: () => null,
        answer_permission: () => null,
        zoom_step: ({ id, delta = 0 }) => {
          const n = findNode(id);
          if (!n) return 1;
          n.zoom = delta === 0 ? 1 : Math.max(0.25, Math.min(5, Math.round((n.zoom + delta) * 100) / 100));
          pushState();
          return n.zoom;
        },
        zoom_shell: () => 1,
        toggle_devtools: () => null,
        open_console: () => null,
        menu_action: () => null,
        window_ctl: () => null,
        reload: () => clone(state.snapshot),
        reload_hard: () => clone(state.snapshot),
        go_back: () => clone(state.snapshot),
        go_forward: () => clone(state.snapshot),
        // ---- 密码保险库（P1-6） ----
        sync_status: () => clone(state.sync),
        sync_test_connection: ({ baseUrl, username, password }) => {
          if (!baseUrl || !username || !password) throw new Error('请填写 WebDAV 地址、账号与应用密码');
          return null;
        },
        sync_configure: (args) => {
          if (!args.masterPassword) throw new Error('请输入主密码（与保险库相同）');
          Object.assign(state.sync, {
            configured: true, unlocked: true, auto_unlock: true, preset: args.preset,
            base_url: args.baseUrl, username: args.username,
            history_enabled: !!args.historyEnabled,
            last_sync_at: Date.now(), last_error: '', pending_events: 0,
            syncing: false, sync_phase: '',
          });
          return clone(state.sync);
        },
        sync_unlock: ({ masterPassword }) => {
          if (!masterPassword) throw new Error('主密码不正确');
          state.sync.unlocked = true;
          state.sync.auto_unlock = true;
          state.sync.last_sync_at = Date.now();
          return clone(state.sync);
        },
        sync_now: () => {
          state.sync.last_sync_at = Date.now();
          state.sync.syncing = false;
          state.sync.sync_phase = '';
          return clone(state.sync);
        },
        sync_lock: () => {
          state.sync.unlocked = false;
          state.sync.auto_unlock = false;
          state.sync.syncing = false;
          state.sync.sync_phase = '';
          return clone(state.sync);
        },
        sync_set_history: ({ enabled }) => {
          state.sync.history_enabled = !!enabled;
          return clone(state.sync);
        },
        vault_status: () => clone(vaultStatus()),
        vault_setup: ({ password }) => {
          state.vault.initialized = true;
          state.vault.unlocked = true;
          state.vault.has_recovery = true;
          state.vault.password = password;
          emitVault();
          return { recoveryCode: state.vault.recovery, status: clone(vaultStatus()) };
        },
        vault_unlock: ({ password }) => {
          if (password !== state.vault.password) throw new Error('主密码不正确');
          state.vault.unlocked = true;
          emitVault();
          return clone(vaultStatus());
        },
        vault_unlock_recovery: ({ code }) => {
          if (String(code || '').trim().toUpperCase() !== state.vault.recovery) throw new Error('恢复码无效');
          state.vault.unlocked = true;
          emitVault();
          return clone(vaultStatus());
        },
        vault_unlock_os: () => {
          state.vault.unlocked = true;
          emitVault();
          return clone(vaultStatus());
        },
        vault_lock: () => {
          state.vault.unlocked = false;
          emitVault();
          for (const cb of state.listeners['vault-locked'] || []) cb({ payload: null });
          return clone(vaultStatus());
        },
        vault_list: () => {
          if (!state.vault.unlocked) throw new Error('保险库已锁定');
          return clone(state.vault.entries);
        },
        vault_save_entry: ({ entry }) => {
          if (!state.vault.unlocked) throw new Error('保险库已锁定');
          const domain = String((entry && entry.domain) || '')
            .trim()
            .toLowerCase()
            .replace(/^https?:\/\//, '')
            .replace(/^www\./, '')
            .replace(/\/.*$/, '');
          if (!domain) throw new Error('请输入站点域名');
          if (!entry.password && !entry.totp) throw new Error('密码不能为空');
          const now = Date.now();
          const username = entry.username || '';
          let existing = entry.id
            ? state.vault.entries.find((e) => e.id === entry.id)
            : state.vault.entries.find((e) => e.domain === domain && (e.username || '') === username);
          if (existing) {
            Object.assign(existing, {
              domain,
              url: entry.url || '',
              title: entry.title || '',
              username,
              password: entry.password || '',
              totp: entry.totp || '',
              notes: entry.notes || '',
              has_totp: !!entry.totp,
              updated_at: now,
            });
            emitVault();
            return clone(existing);
          }
          const rec = {
            id: entry.id || `ve-${++state.vault.seq}`,
            domain,
            url: entry.url || '',
            title: entry.title || '',
            username,
            password: entry.password || '',
            totp: entry.totp || '',
            notes: entry.notes || '',
            has_totp: !!entry.totp,
            created_at: now,
            updated_at: now,
            last_used_at: 0,
          };
          state.vault.entries.push(rec);
          emitVault();
          return clone(rec);
        },
        vault_delete_entry: ({ id }) => {
          state.vault.entries = state.vault.entries.filter((e) => e.id !== id);
          emitVault();
          return null;
        },
        vault_totp_code: ({ id }) => {
          const e = state.vault.entries.find((x) => x.id === id);
          if (!e || !e.totp) throw new Error('该条目未配置 TOTP');
          return { code: '123456', remaining: 23, period: 30 };
        },
        vault_generate_password: ({ length = 20, upper, lower, digits, symbols } = {}) => {
          let pool = '';
          if (upper !== false) pool += 'ABCDEFGHJKLMNPQRSTUVWXYZ';
          if (lower !== false) pool += 'abcdefghijkmnpqrstuvwxyz';
          if (digits !== false) pool += '23456789';
          if (symbols !== false) pool += '!@#$%^&*';
          if (!pool) throw new Error('至少选择一种字符类型');
          const n = Math.max(8, Math.min(128, length | 0));
          let out = '';
          for (let i = 0; i < n; i++) out += pool[(i * 7 + 3) % pool.length];
          return out;
        },
        vault_set_auto_lock: ({ minutes }) => {
          state.vault.auto_lock_minutes = [0, 5, 15, 30, 60].includes(minutes) ? minutes : 15;
          emitVault();
          return clone(vaultStatus());
        },
        vault_change_password: ({ old, new: nw }) => {
          if (old !== state.vault.password) throw new Error('当前主密码不正确');
          if (String(nw || '').length < 8) throw new Error('新主密码至少 8 个字符');
          state.vault.password = nw;
          emitVault();
          return clone(vaultStatus());
        },
        vault_regenerate_recovery: () => {
          state.vault.recovery = '1111-2222-3333-4444-5555-6666-7777-8888';
          emitVault();
          return { recoveryCode: state.vault.recovery };
        },
        vault_os_enable: () => {
          state.vault.os_unlock = true;
          state.vault.os_backend = state.vault.platform_os;
          emitVault();
          return clone(vaultStatus());
        },
        vault_os_disable: () => {
          state.vault.os_unlock = false;
          state.vault.os_backend = '';
          emitVault();
          return clone(vaultStatus());
        },
        vault_export: ({ passphrase }) => {
          if (!state.vault.unlocked) throw new Error('保险库已锁定');
          if (String(passphrase || '').length < 8) throw new Error('导出密码至少 8 个字符');
          return { path: state.vault.exportPath };
        },
        vault_import: ({ content, passphrase }) => {
          if (!state.vault.unlocked) throw new Error('请先解锁保险库再导入');
          state.lastVaultImport = { content, passphrase: passphrase || '' };
          return clone(
            state.vaultImportReport || { source: 'Chrome CSV', imported: 2, updated: 1, skipped: 0, warnings: [] }
          );
        },
        vault_fill_active: () => ({ count: state.vault.fillCount }),
        vault_save_prompt_answer: ({ token, action }) => {
          state.lastSaveAnswer = { token, action };
          if (action === 'save' && !state.vault.unlocked) throw new Error('保险库已锁定');
          return null;
        },
        ai_status: () => clone(state.ai),
        ai_save_config: ({ patch }) => {
          const p = patch || {};
          if (p.enabled !== undefined) state.ai.enabled = !!p.enabled;
          if (p.contextEnabled !== undefined) state.ai.context_enabled = !!p.contextEnabled;
          if (p.baseUrl !== undefined) state.ai.base_url = p.baseUrl;
          if (p.model !== undefined) state.ai.model = p.model;
          return clone(state.ai);
        },
        set_ai_panel: ({ open }) => {
          state.aiPanelCalls.push({ open: !!open });
          state.aiPanelOpen = !!open;
          return null;
        },
        ai_page_extract: ({ tabId }) => {
          if (state.ai.context_enabled === false) {
            throw new Error('已在 AI 设置中关闭页面上下文，开启后才能读取当前页。');
          }
          if (state.aiPageError) throw new Error(state.aiPageError);
          const a = activeNode() || {};
          const c = state.aiPageCtx;
          const blocks = c.blocks || [];
          return clone({
            tabId: tabId || a.id || '',
            url: c.url || a.url || '',
            title: c.title || a.title || '',
            lang: c.lang || 'zh-CN',
            blocks,
            selection: c.selection || '',
            chars: c.chars !== undefined ? c.chars : blocks.reduce((n, b) => n + String(b.text || '').length, 0),
            truncated: !!c.truncated,
          });
        },
        ai_page_tables: () => {
          if (state.ai.context_enabled === false) {
            throw new Error('已在 AI 设置中关闭页面上下文，开启后才能读取当前页。');
          }
          return clone({ tables: state.aiPageTables || [] });
        },
        ai_page_reveal: ({ tabId, blockId }) => {
          state.lastReveal = { tabId, blockId };
          return null;
        },
        ai_export_table: ({ tabId, tableId }) => {
          state.lastTableExport = { tabId, tableId };
          return { path: `/tmp/pinea-table-${tableId}.csv` };
        },
        ai_save_key: ({ key }) => {
          if (!String(key || '').trim()) throw new Error('API Key 不能为空');
          state.lastAiKey = key;
          state.ai.key_configured = true;
          state.ai.key_error = '';
          return clone(state.ai);
        },
        ai_clear_key: () => {
          state.ai.key_configured = false;
          state.ai.key_error = '';
          return clone(state.ai);
        },
        ai_chat: ({ streamId, messages, feature }) => {
          if (state.aiError) throw new Error(state.aiError);
          if (!state.ai.key_configured) throw new Error('尚未配置 API Key，请先在设置中填写');
          const chunks = feature !== 'test' && state.aiPageChunks ? state.aiPageChunks : state.aiChunks;
          for (const delta of chunks) {
            for (const cb of state.listeners['ai-stream'] || []) {
              cb({ payload: { stream_id: streamId, delta } });
            }
          }
          state.ai.calls += 1;
          state.ai.prompt_tokens += state.aiUsage.prompt_tokens;
          state.ai.completion_tokens += state.aiUsage.completion_tokens;
          state.lastAiChat = { streamId, messages, feature };
          return {
            ok: true,
            text: chunks.join(''),
            prompt_tokens: state.aiUsage.prompt_tokens,
            completion_tokens: state.aiUsage.completion_tokens,
            model: state.ai.model,
          };
        },
        ai_test_connection: ({ streamId, key, baseUrl, model }) => {
          if (state.aiError) throw new Error(state.aiError);
          const k = String(key || '').trim();
          if (!k && !state.ai.key_configured) throw new Error('尚未配置 API Key，请先在设置中填写');
          const m = String(model || '').trim();
          if (!m) throw new Error('模型名称不能为空');
          const chunks = state.aiChunks;
          for (const delta of chunks) {
            for (const cb of state.listeners['ai-stream'] || []) {
              cb({ payload: { stream_id: streamId, delta } });
            }
          }
          state.ai.calls += 1;
          state.ai.prompt_tokens += state.aiUsage.prompt_tokens;
          state.ai.completion_tokens += state.aiUsage.completion_tokens;
          state.lastAiTest = { streamId, key: k, baseUrl, model: m };
          return {
            ok: true,
            text: chunks.join(''),
            prompt_tokens: state.aiUsage.prompt_tokens,
            completion_tokens: state.aiUsage.completion_tokens,
            model: m,
          };
        },
        // ---- 任务代理（P1-2） ----
        ai_agent_start: ({ goal, tabId, resume }) => {
          if (state.aiAgentError) throw new Error(state.aiAgentError);
          if (!state.ai.enabled) throw new Error('AI 助手未启用，请先在 AI 设置中开启');
          if (!state.ai.key_configured) throw new Error('尚未配置 API Key，请先在 AI 设置中填写');
          // resume 为续跑上下文：沿用其起始标签，否则绑定当前标签。
          state.lastAgentStart = resume ? { goal, tabId, resume } : { goal, tabId };
          const bound = resume ? resume.origin || '' : tabId || (activeNode() || {}).id || '';
          return { taskId: 't-test', tabId: bound };
        },
        ai_agent_confirm: ({ taskId, decision }) => {
          state.lastAgentConfirm = { taskId, decision };
          return null;
        },
        ai_agent_cancel: ({ taskId }) => {
          state.lastAgentCancel = { taskId };
          return null;
        },
        ai_agent_tasks: ({ tabId } = {}) =>
          clone(tabId ? state.agentTasks.filter((t) => t.tabId === tabId) : state.agentTasks),
        ai_agent_task_detail: ({ taskId }) =>
          clone(state.agentTaskDetails[taskId] || state.agentTaskDetail || { task: null, steps: [] }),
      };

      const vaultStatus = () => ({
        available: state.vault.available,
        initialized: state.vault.initialized,
        unlocked: state.vault.unlocked,
        os_unlock: state.vault.os_unlock,
        os_backend: state.vault.os_backend,
        has_recovery: state.vault.has_recovery,
        auto_lock_minutes: state.vault.auto_lock_minutes,
        entry_count: state.vault.entries.length,
        platform_os: state.vault.platform_os,
        retry_after_secs: state.vault.retry_after_secs,
      });
      const emitVault = () => {
        for (const cb of state.listeners['vault-changed'] || []) cb({ payload: clone(vaultStatus()) });
      };

      window.__mock = {
        state,
        calls: state.calls,
        emit(name, payload) {
          for (const cb of state.listeners[name] || []) cb({ payload });
        },
        callsOf(cmd) {
          return state.calls.filter((c) => c.cmd === cmd);
        },
      };

      window.__PINEA__ = {
        invoke: async (cmd, args = {}) => {
          state.calls.push({ cmd, args: clone(args) });
          const h = handlers[cmd];
          return h ? h(args) : null;
        },
        listen: async (name, cb) => {
          (state.listeners[name] = state.listeners[name] || []).push(cb);
          return () => {};
        },
        transformCallback: () => 0,
        convertFileSrc: (p) => p,
      };
    },
    { snapshot, opts }
  );
}

async function waitBoot(page) {
  await page.waitForFunction(() => {
    const m = window.__mock;
    return !!(m && m.state.calls.some((c) => c.cmd === 'get_snapshot'));
  });
  await page.evaluate(
    () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r())))
  );
}

/** Install mock, open the real UI, wait until the first snapshot is rendered. */
async function boot(page, snapshot = makeSnapshot(), opts = {}) {
  if (opts.mac) {
    await page.addInitScript(() => {
      Object.defineProperty(navigator, 'platform', { get: () => 'MacIntel' });
      Object.defineProperty(navigator, 'userAgent', {
        get: () =>
          'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Safari/605.1.15',
      });
    });
  }
  await installMock(page, snapshot, opts);
  await page.goto('/index.html');
  await waitBoot(page);
  return page;
}

async function callsOf(page, cmd) {
  return page.evaluate((c) => window.__mock.callsOf(c), cmd);
}

async function lastCall(page, cmd) {
  const list = await callsOf(page, cmd);
  return list.length ? list[list.length - 1].args : null;
}

async function invocationCount(page, cmd) {
  return (await callsOf(page, cmd)).length;
}

/** Fire a backend event (state-changed / toast / permission-request / ...) and let the UI settle. */
async function emit(page, name, payload) {
  await page.evaluate(([n, p]) => window.__mock.emit(n, p), [name, payload]);
  await page.evaluate(
    () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r())))
  );
}

/** Mutate the mock snapshot in place, then push it like Rust's emit_state. */
async function pushSnapshot(page, mutate) {
  const snap = await page.evaluate((src) => {
    const fn = new Function('snap', src);
    fn(window.__mock.state.snapshot);
    window.__mock.emit('state-changed', window.__mock.state.snapshot);
    return window.__mock.state.snapshot;
  }, mutate);
  await page.evaluate(
    () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r())))
  );
  return snap;
}

/** Wait for the next animation frame pair (sidebar renders in rAF). */
async function settle(page) {
  await page.evaluate(
    () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r())))
  );
}

module.exports = {
  boot,
  installMock,
  waitBoot,
  callsOf,
  lastCall,
  invocationCount,
  emit,
  pushSnapshot,
  settle,
  makeSnapshot,
  emptySnapshot,
  incognitoSnapshot,
  node,
  NOW,
  expect,
};
