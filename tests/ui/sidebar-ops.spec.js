const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, lastCall, settle, callsOf } = h;
const { makeSnapshot, node, NOW } = require('./fixtures');

test.describe('侧栏操作', () => {
  test('工作区菜单：切换、新建', async ({ page }) => {
    await boot(page);
    await page.locator('.ws-pill').click();
    await expect(page.locator('.ws-menu')).toBeVisible();
    await expect(page.locator('.ws-row')).toHaveCount(2);
    await expect(page.locator('.ws-row.current .ws-name')).toHaveText('工作');
    await expect(page.locator('[data-action="open-incognito"]')).toBeVisible();

    await page.locator('.ws-row[data-id="ws2"]').click();
    expect(await lastCall(page, 'switch_workspace')).toEqual({ id: 'ws2' });
    await expect(page.locator('.ws-menu')).toHaveCount(0);
    await expect(page.locator('.ws-pill .ws-name')).toHaveText('生活');

    await page.locator('.ws-pill').click();
    await page.locator('.ws-new[data-action="new-ws"]').click();
    const input = page.locator('[data-new-ws]');
    await expect(input).toBeFocused();
    await input.fill('学习');
    await input.press('Enter');
    expect(await lastCall(page, 'create_workspace')).toEqual({ name: '学习' });
    await expect(page.locator('.ws-pill .ws-name')).toHaveText('学习');
    await expect(page.locator('[data-new-ws]')).toHaveCount(0);
  });

  test('最近关闭：展开收起与重新打开', async ({ page }) => {
    await boot(page);
    await expect(page.locator('.recent-closed')).toHaveClass(/open/);
    await expect(page.locator('.recent-closed .rc-row')).toHaveCount(1);

    await page.locator('.recent-closed .rc-row').click();
    expect(await lastCall(page, 'restore_closed')).toEqual({ id: 11 });

    await page.locator('.rc-head').click();
    await expect(page.locator('.recent-closed')).not.toHaveClass(/open/);
    await expect(page.locator('.recent-closed .rc-row')).toHaveCount(0);
  });

  test('分组折叠与整组操作菜单', async ({ page }) => {
    await boot(page);
    await page.locator('.group-head[data-id="g-research"] .group-name').click();
    expect(await lastCall(page, 'toggle_group')).toEqual({ id: 'g-research' });
    await expect(page.locator('.group[data-group-id="g-research"]')).toHaveClass(/collapsed/);

    await page.locator('.group-head[data-id="g-research"]').click({ button: 'right' });
    const menu = page.locator('.ctx-menu');
    await expect(menu).toBeVisible();
    await expect(menu.locator('.ctx-label')).toHaveText(['整组冷存', '整组归档', '重命名', '删除分组']);
    await menu.locator('.ctx-item', { hasText: '整组冷存' }).click();
    expect(await lastCall(page, 'cold_group')).toEqual({ id: 'g-research' });
    await expect(page.locator('.ctx-menu')).toHaveCount(0);
    await expect(page.locator('.tab-row[data-id="n4"]')).toHaveClass(/state-cold/);
  });

  test('标签右键菜单：收藏、冷存、强制新标签打开', async ({ page }) => {
    await boot(page);
    const row = page.locator('.tab-row[data-id="n2"]');
    await row.click({ button: 'right' });
    const menu = page.locator('.ctx-menu');
    await expect(menu).toBeVisible();
    await expect(menu.locator('.ctx-label')).toContainText([
      '打开',
      '在新标签中强制打开',
      '固定标签',
      '收藏标签（关闭后归档）',
      '立即冷存',
      '移到「研究」',
      '关闭标签页',
    ]);

    await menu.locator('.ctx-item', { hasText: '收藏标签（关闭后归档）' }).click();
    expect(await lastCall(page, 'toggle_retained')).toEqual({ id: 'n2' });
    await expect(page.locator('.tab-row[data-id="n2"] .flag-keep')).toHaveCount(1);

    await row.click({ button: 'right' });
    await page.locator('.ctx-menu .ctx-item', { hasText: '立即冷存' }).click();
    expect(await lastCall(page, 'cold_tab')).toEqual({ id: 'n2' });
    await expect(page.locator('.tab-row[data-id="n2"]')).toHaveClass(/state-cold/);

    await row.click({ button: 'right' });
    await page.locator('.ctx-menu .ctx-item', { hasText: '在新标签中强制打开' }).click();
    expect(await lastCall(page, 'open_url')).toEqual({
      url: 'https://developer.mozilla.org/',
      opts: { forceNew: true },
    });
  });

  test('归档标签：恢复并打开', async ({ page }) => {
    await boot(page);
    await page.locator('.group-head[data-id="g-archive"] .group-name').click();
    const row = page.locator('.tab-row[data-id="n5"]');
    await expect(row).toBeVisible();
    await expect(row).toHaveClass(/state-archived/);

    await row.click({ button: 'right' });
    await expect(page.locator('.ctx-menu .ctx-label')).toHaveText(['恢复并打开', '彻底删除']);
    await page.locator('.ctx-menu .ctx-item', { hasText: '恢复并打开' }).click();
    expect(await lastCall(page, 'open_archived')).toEqual({ id: 'n5' });
    await expect(page.locator('.tab-row[data-id="n5"]')).toHaveClass(/active/);
  });

  test('归档标签：彻底删除需要二次确认', async ({ page }) => {
    await boot(page);
    await page.locator('.group-head[data-id="g-archive"] .group-name').click();
    const row = page.locator('.tab-row[data-id="n5"]');
    await expect(row).toBeVisible();

    await row.click({ button: 'right' });
    await page.locator('.ctx-menu .ctx-item', { hasText: '彻底删除' }).click();
    await expect(page.locator('.confirm h3')).toHaveText('彻底删除标签');
    await page.locator('[data-action="confirm-no"]').click();
    await expect(page.locator('.confirm')).toHaveCount(0);
    expect(await page.evaluate(() => window.__mock.state.calls.some((c) => c.cmd === 'delete_node'))).toBe(false);

    await row.click({ button: 'right' });
    await page.locator('.ctx-menu .ctx-item', { hasText: '彻底删除' }).click();
    await page.locator('[data-action="confirm-yes"]').click();
    expect(await lastCall(page, 'delete_node')).toEqual({ id: 'n5' });
    await expect(page.locator('.tab-row[data-id="n5"]')).toHaveCount(0);
  });

  test('冷存标签悬停显示摘要卡片', async ({ page }) => {
    await boot(page);
    await page.locator('.tab-row[data-id="n3"] .tab-title').hover();
    const card = page.locator('.hover-card');
    await expect(card).toBeVisible();
    await expect(card.locator('.hc-title')).toHaveText('维基百科');
    await expect(card.locator('.hc-url')).toHaveText('https://zh.wikipedia.org/wiki/浏览器');
    await expect(card.locator('.hc-meta')).toContainText('最后访问');

    // 卡片可点击：鼠标移到卡片上不会消失，按钮直接恢复页面。
    const open = card.locator('[data-hc-open]');
    await expect(open).toHaveText('恢复页面');
    await open.click();
    await expect.poll(async () => await lastCall(page, 'activate_tab')).toEqual({ id: 'n3' });
    await expect(page.locator('.hover-card')).toHaveCount(0);
  });

  test('归档标签悬停卡片可直接恢复并打开', async ({ page }) => {
    await boot(page);
    await page.locator('.group-head[data-id="g-archive"] .group-name').click();
    await page.locator('.tab-row[data-id="n5"] .tab-title').hover();

    const open = page.locator('.hover-card [data-hc-open]');
    await expect(open).toHaveText('恢复并打开');
    await open.click();
    await expect.poll(async () => await lastCall(page, 'open_archived')).toEqual({ id: 'n5' });
    await expect(page.locator('.hover-card')).toHaveCount(0);
  });

  test('卡片打开期间经过其他标签行不会替换内容', async ({ page }) => {
    await boot(page);
    await page.locator('.group-head[data-id="g-archive"] .group-name').click();
    await page.locator('.tab-row[data-id="n3"] .tab-title').hover();

    const card = page.locator('.hover-card');
    await expect(card.locator('.hc-title')).toHaveText('维基百科');
    // 模拟鼠标移向卡片途中扫过归档行：卡片内容必须保持不变，
    // 否则按钮会在点击前被替换掉。
    await page.locator('.tab-row[data-id="n5"]').dispatchEvent('mouseover');
    await expect(card.locator('.hc-title')).toHaveText('维基百科');
    await expect(card.locator('[data-hc-open]')).toHaveText('恢复页面');
  });

  test('点击别处收起悬停卡片，不遮挡其他标签', async ({ page }) => {
    await boot(page);
    await page.locator('.tab-row[data-id="n3"] .tab-title').hover();
    await expect(page.locator('.hover-card')).toBeVisible();

    // 卡片盖住了相邻行：这次点击必须落到真正想点的标签上，而不是被卡片吃掉。
    await page.locator('.tab-row[data-id="n1"] .tab-title').click();
    await expect(page.locator('.hover-card')).toHaveCount(0);
    expect(await lastCall(page, 'activate_tab')).toEqual({ id: 'n1' });
  });

  test('点卡片空白处收起卡片，不会误触发恢复', async ({ page }) => {
    await boot(page);
    await page.locator('.tab-row[data-id="n3"] .tab-title').hover();
    const card = page.locator('.hover-card');
    await expect(card).toBeVisible();
    await card.locator('.hc-meta').click();
    await expect(page.locator('.hover-card')).toHaveCount(0);
    expect(await callsOf(page, 'activate_tab')).toHaveLength(0);
  });

  test('鼠标移到顶栏等非标签区域后卡片收起', async ({ page }) => {
    await boot(page);
    await page.locator('.tab-row[data-id="n3"] .tab-title').hover();
    await expect(page.locator('.hover-card')).toBeVisible();
    await page.locator('#topbar').hover();
    await expect(page.locator('.hover-card')).toHaveCount(0);
  });

  test('侧栏滚动与窗口失焦时收起悬停卡片', async ({ page }) => {
    await boot(page);
    await page.locator('.tab-row[data-id="n3"] .tab-title').hover();
    await expect(page.locator('.hover-card')).toBeVisible();
    // 滚动后卡片锚点已经不准，直接收起。
    await page.evaluate(() => document.querySelector('#sidebar').dispatchEvent(new Event('scroll')));
    await expect(page.locator('.hover-card')).toHaveCount(0);

    // 鼠标先移开再回到行上（原地不动不会再触发 mouseover）
    await page.locator('#topbar').hover();
    await page.locator('.tab-row[data-id="n3"] .tab-title').hover();
    await expect(page.locator('.hover-card')).toBeVisible();
    await page.evaluate(() => window.dispatchEvent(new Event('blur')));
    await expect(page.locator('.hover-card')).toHaveCount(0);
  });

  test('新建分组后进入原地重命名', async ({ page }) => {
    await boot(page);
    await page.locator('.new-group-btn').click();
    expect(await lastCall(page, 'create_group')).toEqual({ name: '新分组' });

    const input = page.locator('[data-rename-group]');
    await expect(input).toBeFocused();
    await expect(input).toHaveValue('新分组');
    const gid = await input.getAttribute('data-rename-group');
    await input.fill('阅读');
    await input.press('Enter');
    await settle(page);
    expect(await lastCall(page, 'rename_group')).toEqual({ id: gid, name: '阅读' });
    await expect(page.locator(`.group[data-group-id="${gid}"] .group-name`)).toHaveText('阅读');
  });

  test('同站标签折叠成一行并可展开', async ({ page }) => {
    const s = makeSnapshot();
    s.groups[0].nodes.push(
      node({ id: 'n6', title: '新闻 A', url: 'https://news.example.com/a', state: 'cold', accessed_at: NOW - 60_000 }),
      node({ id: 'n7', title: '新闻 B', url: 'https://news.example.com/b', state: 'cold', accessed_at: NOW - 120_000 })
    );
    await boot(page, s);

    const fold = page.locator('.site-fold');
    await expect(fold).toHaveCount(1);
    await expect(fold).toContainText('news.example.com');
    await expect(fold.locator('.folder-count')).toHaveText('2');
    await expect(page.locator('.tab-row', { hasText: '新闻 A' })).toHaveCount(0);

    await fold.click();
    await expect(page.locator('.tab-row', { hasText: '新闻 A' })).toHaveCount(1);
    await expect(page.locator('.tab-row', { hasText: '新闻 B' })).toHaveCount(1);

    await page.locator('.site-fold').click();
    await expect(page.locator('.tab-row', { hasText: '新闻 A' })).toHaveCount(0);
  });
});
