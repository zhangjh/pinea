const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, makeSnapshot, lastCall, callsOf, emit } = h;

function historyFixture() {
  const now = new Date();
  const today = (h, m) => new Date(now.getFullYear(), now.getMonth(), now.getDate(), h, m).getTime();
  const yesterday = (h, m) =>
    new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1, h, m).getTime();
  return [
    { id: 1, url: 'https://www.rust-lang.org/', title: 'Rust 官网', domain: 'www.rust-lang.org', visited_at: today(10, 30) },
    { id: 2, url: 'https://news.example.com/world', title: '今日要闻', domain: 'news.example.com', visited_at: today(9, 15) },
    { id: 3, url: 'https://docs.example.com/guide', title: '使用指南', domain: 'docs.example.com', visited_at: yesterday(20, 0) },
  ];
}

test.describe('下载面板', () => {
  test('展示下载状态、路径与风险分级提示', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-downloads"]').click();

    const modal = page.locator('.modal');
    await expect(modal).toBeVisible();
    await expect(modal.locator('h2')).toHaveText('下载内容');
    const rows = modal.locator('.dl-row');
    await expect(rows).toHaveCount(3);
    await expect(modal.locator('.dl-name')).toHaveText(['setup.exe', 'report.docm', 'manual.pdf']);
    await expect(modal.locator('.dl-state')).toHaveText(['已完成', '已完成', '已完成']);
    await expect(rows.nth(0).locator('.dl-sub')).toContainText('Downloads\\Pinea\\setup.exe');

    await expect(modal.locator('.dl-risk.high')).toHaveCount(1);
    await expect(modal.locator('.dl-risk.high')).toContainText('可执行文件或安装包');
    await expect(modal.locator('.dl-risk.caution')).toHaveCount(1);
    await expect(modal.locator('.dl-risk.caution')).toContainText('启用宏');
    await expect(rows.nth(2).locator('.dl-risk')).toHaveCount(0);
  });

  test('已完成下载可打开文件或所在文件夹，面板头部显示保存目录', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-downloads"]').click();

    const modal = page.locator('.modal');
    await expect(modal.locator('.dl-head-dir')).toContainText('C:\\Users\\me\\Downloads\\Pinea');
    const row = modal.locator('.dl-row').nth(2);
    await row.locator('[data-action="open-download"]').click();
    expect(await lastCall(page, 'open_download')).toEqual({
      path: 'C:\\Users\\me\\Downloads\\Pinea\\manual.pdf',
    });
    await row.locator('[data-action="reveal-download"]').click();
    expect(await lastCall(page, 'reveal_download')).toEqual({
      path: 'C:\\Users\\me\\Downloads\\Pinea\\manual.pdf',
    });
  });

  test('下载完成 toast 带打开文件 / 打开所在文件夹动作', async ({ page }) => {
    await boot(page);
    await emit(page, 'toast', {
      kind: 'success',
      title: '下载完成',
      text: 'manual.pdf',
      actions: [
        { id: 'open-download', label: '打开文件', path: 'D:\\Files\\manual.pdf' },
        { id: 'reveal-download', label: '打开所在文件夹', path: 'D:\\Files\\manual.pdf' },
      ],
    });
    const toastEl = page.locator('#toasts .toast.success');
    await expect(toastEl).toContainText('manual.pdf');
    await toastEl.locator('[data-action="reveal-download"]').click();
    expect(await lastCall(page, 'reveal_download')).toEqual({ path: 'D:\\Files\\manual.pdf' });
    await expect(page.locator('#toasts .toast.success')).toHaveCount(0);
  });

  test('下载中实时显示进度提示，完成后进度收起', async ({ page }) => {
    const s = makeSnapshot();
    s.downloads = [
      {
        id: 7,
        url: 'https://example.com/big.dmg',
        filename: 'big.dmg',
        path: '/Users/me/Downloads/Pinea/big.dmg',
        state: 'downloading',
        created_at: h.NOW,
        risk: '',
        risk_reason: '',
      },
    ];
    await boot(page, s);

    await emit(page, 'download-progress', { id: 7, filename: 'big.dmg', received: 0, speed: 0 });
    const toastEl = page.locator('#toasts .toast.dl-progress');
    await expect(toastEl).toHaveCount(1);
    await expect(toastEl.locator('.toast-title')).toHaveText('正在下载');
    await expect(toastEl.locator('.toast-text')).toHaveText('big.dmg');
    await expect(toastEl.locator('.dl-prog-text')).toHaveText('等待数据…');

    await emit(page, 'download-progress', { id: 7, filename: 'big.dmg', received: 1572864, speed: 524288 });
    await expect(toastEl.locator('.dl-prog-text')).toHaveText('1.5 MB · 512 KB/s');
    await expect(page.locator('#top-toast .tt-prog')).toHaveText(' · 1.5 MB · 512 KB/s');

    // 同一下载的后续进度原地更新，不新增重复 toast。
    await emit(page, 'download-progress', { id: 7, filename: 'big.dmg', received: 3145728, speed: 1048576 });
    await expect(page.locator('#toasts .toast.dl-progress')).toHaveCount(1);
    await expect(toastEl.locator('.dl-prog-text')).toHaveText('3.0 MB · 1.0 MB/s');

    await page.locator('[data-action="open-downloads"]').click();
    const row = page.locator('.modal .dl-row[data-dlid="7"]');
    await expect(row.locator('.dl-state')).toHaveText('下载中');
    await expect(row.locator('.dl-prog-text')).toHaveText('3.0 MB · 1.0 MB/s');
    await emit(page, 'download-progress', { id: 7, filename: 'big.dmg', received: 4194304, speed: 0 });
    await expect(row.locator('.dl-prog-text')).toHaveText('4.0 MB');

    await h.pushSnapshot(page, "snap.downloads[0].state = 'done';");
    await expect(row.locator('.dl-state')).toHaveText('已完成');
    await expect(row.locator('.dl-prog')).toHaveCount(0);
    await expect(page.locator('#toast-layer .toast.dl-progress')).toHaveCount(0);
  });

  test('打开下载面板时不重复显示下载提示 toast', async ({ page }) => {
    const s = makeSnapshot();
    s.platform = 'macos';
    s.downloads = [
      {
        id: 6,
        url: 'https://example.com/big.dmg',
        filename: 'big.dmg',
        path: '/Users/me/Downloads/Pinea/big.dmg',
        state: 'downloading',
        created_at: h.NOW,
        risk: '',
        risk_reason: '',
      },
    ];
    await boot(page, s);
    await emit(page, 'download-progress', { id: 6, filename: 'big.dmg', received: 1048576, speed: 524288 });
    await expect(page.locator('#toasts .toast.dl-progress[data-dlid="6"]')).toHaveCount(1);

    // 面板行已有进度与操作，进度 toast 不再浮在面板上重复一遍。
    await page.locator('[data-action="open-downloads"]').click();
    await expect(page.locator('.modal .dl-row[data-dlid="6"] .dl-prog-text')).toHaveText('1.0 MB · 512 KB/s');
    await expect(page.locator('#toast-layer .toast[data-dlid="6"]')).toHaveCount(0);

    // 暂停后的状态 toast 同样不在面板上方重复。
    await h.pushSnapshot(page, "snap.downloads[0].state = 'paused';");
    await expect(page.locator('#toast-layer .toast[data-dlid="6"]')).toHaveCount(0);
    await expect(page.locator('.modal .dl-row[data-dlid="6"] .dl-state')).toHaveText('已暂停');

    // 关闭面板后，未过期的提示回到侧栏。
    await page.keyboard.press('Escape');
    await expect(page.locator('.modal')).toHaveCount(0);
    await expect(page.locator('#toasts .toast[data-dlid="6"] .toast-title')).toHaveText('已暂停');
  });

  test('macOS 下载中可暂停、继续与停止', async ({ page }) => {
    const s = makeSnapshot();
    s.platform = 'macos';
    s.downloads = [
      {
        id: 9,
        url: 'https://example.com/big.dmg',
        filename: 'big.dmg',
        path: '/Users/me/Downloads/Pinea/big.dmg',
        state: 'downloading',
        created_at: h.NOW,
        risk: '',
        risk_reason: '',
      },
    ];
    await boot(page, s);
    await page.locator('[data-action="open-downloads"]').click();
    const row = page.locator('.modal .dl-row[data-dlid="9"]');
    await expect(row.locator('.dl-state')).toHaveText('下载中');
    await row.locator('[data-action="pause-download"]').click();
    expect(await lastCall(page, 'pause_download')).toEqual({ id: 9 });

    await h.pushSnapshot(page, "snap.downloads[0].state = 'pausing';");
    await expect(row.locator('.dl-state')).toHaveText('暂停中');
    await expect(row.locator('.dl-actions')).toHaveCount(0);

    await h.pushSnapshot(page, "snap.downloads[0].state = 'paused';");
    await expect(row.locator('.dl-state')).toHaveText('已暂停');
    await expect(row.locator('.dl-prog')).toHaveCount(0);
    await expect(row.locator('[data-action="pause-download"]')).toHaveCount(0);
    await row.locator('[data-action="resume-download"]').click();
    expect(await lastCall(page, 'resume_download')).toEqual({ id: 9 });

    await h.pushSnapshot(page, "snap.downloads[0].state = 'downloading';");
    await expect(row.locator('[data-action="pause-download"]')).toBeVisible();
    await row.locator('[data-action="stop-download"]').click();
    expect(await lastCall(page, 'cancel_download')).toEqual({ id: 9 });
    await h.pushSnapshot(page, "snap.downloads[0].state = 'canceled';");
    await expect(row.locator('.dl-state')).toHaveText('已停止');
    await expect(row.locator('.dl-actions')).toHaveCount(0);
  });

  test('macOS 进度 toast 可暂停、继续与停止', async ({ page }) => {
    const s = makeSnapshot();
    s.platform = 'macos';
    s.downloads = [
      {
        id: 8,
        url: 'https://example.com/big.dmg',
        filename: 'big.dmg',
        path: '/Users/me/Downloads/Pinea/big.dmg',
        state: 'downloading',
        created_at: h.NOW,
        risk: '',
        risk_reason: '',
      },
    ];
    await boot(page, s);
    await emit(page, 'download-progress', { id: 8, filename: 'big.dmg', received: 1048576, speed: 524288 });
    const toastEl = page.locator('#toasts .toast.dl-progress[data-dlid="8"]');
    await expect(toastEl).toHaveCount(1);
    await expect(toastEl.locator('[data-action="pause-download"]')).toHaveText('暂停');
    await expect(toastEl.locator('[data-action="stop-download"]')).toHaveText('停止');
    await toastEl.locator('[data-action="pause-download"]').click();
    expect(await lastCall(page, 'pause_download')).toEqual({ id: 8 });

    await h.pushSnapshot(page, "snap.downloads[0].state = 'pausing';");
    const dtoast = page.locator('#toasts .toast[data-dlid="8"]');
    await expect(dtoast.locator('.toast-title')).toHaveText('正在暂停');
    await expect(dtoast.locator('.dl-prog')).toHaveCount(0);
    await expect(dtoast.locator('.toast-act')).toHaveCount(0);

    await h.pushSnapshot(page, "snap.downloads[0].state = 'paused';");
    await expect(dtoast.locator('.toast-title')).toHaveText('已暂停');
    await expect(dtoast.locator('.toast-text')).toHaveText('big.dmg');
    await dtoast.locator('[data-action="resume-download"]').click();
    expect(await lastCall(page, 'resume_download')).toEqual({ id: 8 });

    await h.pushSnapshot(page, "snap.downloads[0].state = 'downloading';");
    const resumed = page.locator('#toasts .toast.dl-progress[data-dlid="8"]');
    await expect(resumed).toHaveCount(1);
    await expect(resumed.locator('.toast-title')).toHaveText('正在下载');
    await expect(resumed.locator('[data-action="pause-download"]')).toBeVisible();

    await resumed.locator('[data-action="stop-download"]').click();
    expect(await lastCall(page, 'cancel_download')).toEqual({ id: 8 });
    await h.pushSnapshot(page, "snap.downloads[0].state = 'canceled';");
    await expect(page.locator('#toasts .toast[data-dlid="8"]')).toHaveCount(0);
  });

  test('非 macOS 平台不显示暂停 / 停止操作', async ({ page }) => {
    const s = makeSnapshot();
    s.downloads = [
      {
        id: 5,
        url: 'https://example.com/a.zip',
        filename: 'a.zip',
        path: 'C:\\Users\\me\\Downloads\\Pinea\\a.zip',
        state: 'downloading',
        created_at: h.NOW,
        risk: '',
        risk_reason: '',
      },
    ];
    await boot(page, s);
    await emit(page, 'download-progress', { id: 5, filename: 'a.zip', received: 1024, speed: 0 });
    const toastEl = page.locator('#toasts .toast.dl-progress[data-dlid="5"]');
    await expect(toastEl).toHaveCount(1);
    await expect(toastEl.locator('.toast-act')).toHaveCount(0);
    await page.locator('[data-action="open-downloads"]').click();
    const row = page.locator('.modal .dl-row[data-dlid="5"]');
    await expect(row.locator('.dl-state')).toHaveText('下载中');
    await expect(row.locator('.dl-actions')).toHaveCount(0);
  });

  test('没有下载记录时显示空态', async ({ page }) => {
    const s = makeSnapshot();
    s.downloads = [];
    await boot(page, s);
    await page.locator('[data-action="open-downloads"]').click();
    await expect(page.locator('.modal-empty')).toContainText('还没有下载记录');
  });

  test('下载完成与风险提示 toast 同时出现在侧栏和顶栏', async ({ page }) => {
    await boot(page);
    await emit(page, 'toast', { kind: 'success', title: '下载完成', text: 'setup.exe' });
    await expect(page.locator('#toasts .toast.success')).toContainText('下载完成');
    await expect(page.locator('#toasts .toast.success')).toContainText('setup.exe');
    await expect(page.locator('#top-toast')).toHaveClass(/show/);
    await expect(page.locator('#top-toast .tt-title')).toHaveText('下载完成');

    await emit(page, 'toast', { kind: 'warn', title: '高风险下载', text: 'invoice.pdf.exe：双扩展名伪装' });
    await expect(page.locator('#toasts .toast.warn')).toContainText('高风险下载');
    await expect(page.locator('#top-toast')).toHaveClass(/warn/);
    await expect(page.locator('#top-toast .tt-text')).toContainText('双扩展名伪装');
  });

  test('Escape 关闭下载面板', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-downloads"]').click();
    await expect(page.locator('.modal')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.locator('.modal')).toHaveCount(0);
  });
});

test.describe('历史记录', () => {
  test('按天分组展示并统计条数', async ({ page }) => {
    await boot(page, makeSnapshot(), { history: historyFixture() });
    await page.locator('.rc-all').click();

    await expect(page.locator('.hist-modal')).toBeVisible();
    await expect(page.locator('.hist-count')).toHaveText('共 3 条');
    await expect(page.locator('.hist-day')).toHaveText(['今天', '昨天']);
    await expect(page.locator('.hist-row .hist-title')).toHaveText(['Rust 官网', '今日要闻', '使用指南']);
    await expect(page.locator('.hist-row .hist-time')).toHaveText(['10:30', '09:15', '20:00']);
    expect(await callsOf(page, 'history_list')).toEqual([
      { cmd: 'history_list', args: { query: '', offset: 0, limit: 100 } },
    ]);
  });

  test('搜索、删除与打开历史条目', async ({ page }) => {
    await boot(page, makeSnapshot(), { history: historyFixture() });
    await page.locator('.rc-all').click();
    await expect(page.locator('.hist-row')).toHaveCount(3);

    await page.locator('#hist-input').fill('rust');
    await expect(page.locator('.hist-row')).toHaveCount(1);
    await expect(page.locator('.hist-count')).toHaveText('共 1 条');
    expect(await lastCall(page, 'history_list')).toEqual({ query: 'rust', offset: 0, limit: 100 });

    await page.locator('.hist-del').click();
    expect(await lastCall(page, 'history_delete')).toEqual({ ids: [1] });
    await expect(page.locator('.hist-row')).toHaveCount(0);
    await expect(page.locator('.hist-body')).toContainText('没有匹配的历史记录');
    await expect(page.locator('.hist-count')).toHaveText('共 0 条');

    await page.locator('#hist-input').fill('');
    await expect(page.locator('.hist-row')).toHaveCount(2);
    await page.locator('.hist-del').first().click();
    expect(await lastCall(page, 'history_delete')).toEqual({ ids: [2] });
    await expect(page.locator('.hist-row')).toHaveCount(1);
    await expect(page.locator('.hist-count')).toHaveText('共 1 条');

    await page.locator('.hist-row .hist-title').click();
    expect(await lastCall(page, 'open_url')).toEqual({
      url: 'https://docs.example.com/guide',
      opts: { forceNew: true },
    });
    await expect(page.locator('.hist-modal')).toHaveCount(0);
  });

  test('清空历史需要确认', async ({ page }) => {
    await boot(page, makeSnapshot(), { history: historyFixture() });
    await page.locator('.rc-all').click();
    await page.locator('[data-action="history-clear"]').click();

    await expect(page.locator('.confirm h3')).toHaveText('清空历史记录');
    await page.locator('[data-action="confirm-no"]').click();
    await expect(page.locator('.confirm')).toHaveCount(0);
    expect(await callsOf(page, 'history_clear')).toEqual([]);

    await page.locator('.rc-all').click();
    await expect(page.locator('.hist-modal')).toBeVisible();
    await page.locator('[data-action="history-clear"]').click();
    await page.locator('[data-action="confirm-yes"]').click();
    expect(await callsOf(page, 'history_clear')).toHaveLength(1);
    await expect(page.locator('.hist-modal')).toHaveCount(0);
    await expect(page.locator('#toasts .toast.success')).toContainText('历史已清空');
  });

  test('超过一页时显示加载更多并按偏移续读', async ({ page }) => {
    const now = Date.now();
    const many = Array.from({ length: 150 }, (_, i) => ({
      id: i + 1,
      url: `https://site${i}.example.com/`,
      title: `条目 ${i}`,
      domain: `site${i}.example.com`,
      visited_at: now - i * 60_000,
    }));
    await boot(page, makeSnapshot(), { history: many });
    await page.locator('.rc-all').click();

    await expect(page.locator('.hist-row')).toHaveCount(100);
    const more = page.locator('.hist-more');
    await expect(more).toHaveText('加载更多（100 / 150）');
    // Scrolling to the bottom triggers the next page automatically.
    await page.locator('#hist-body').evaluate((el) => {
      el.scrollTop = el.scrollHeight;
    });
    await expect(page.locator('.hist-row')).toHaveCount(150);
    await expect(page.locator('.hist-more')).toHaveCount(0);
    const calls = await callsOf(page, 'history_list');
    expect(calls.map((c) => c.args.offset)).toEqual([0, 100]);
  });

  test('Escape 关闭历史面板', async ({ page }) => {
    await boot(page, makeSnapshot(), { history: historyFixture() });
    await page.locator('.rc-all').click();
    await expect(page.locator('.hist-modal')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.locator('.hist-modal')).toHaveCount(0);
    expect(await lastCall(page, 'set_overlay')).toEqual({ open: false });
  });
});
