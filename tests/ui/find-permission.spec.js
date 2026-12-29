const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, makeSnapshot, lastCall, callsOf, emit } = h;

test.describe('页内查找', () => {
  test('Ctrl+F 打开查找，输入后调用 find_in_page，回车/Shift+回车切换方向', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+f');

    await expect(page.locator('#topbar')).toHaveClass(/finding/);
    await expect(page.locator('#find-input')).toBeFocused();

    await page.locator('#find-input').fill('example');
    await expect
      .poll(async () => lastCall(page, 'find_in_page'))
      .toEqual({ id: 'n1', query: 'example', forward: true });
    const find = await page.evaluate(() => {
      window.__mock.state.find = { count: 5, index: 1 };
    });
    void find;
    await page.locator('#find-input').press('Enter');
    await expect(page.locator('#find-count')).toHaveText('2/5');

    await page.locator('#find-input').press('Shift+Enter');
    await expect
      .poll(async () => (await callsOf(page, 'find_in_page')).map((c) => c.args.forward))
      .toEqual([true, true, false]);

    await page.evaluate(() => {
      window.__mock.state.find = { count: 0, index: -1 };
    });
    await page.locator('#find-input').press('Enter');
    await expect(page.locator('#find-count')).toHaveText('无结果');
    await expect(page.locator('#find-count')).toHaveClass(/none/);
  });

  test('关闭查找会清理高亮并恢复活动标签', async ({ page }) => {
    await boot(page);
    await page.locator('[data-action="open-find"]').click();
    await expect(page.locator('#topbar')).toHaveClass(/finding/);

    await page.locator('#find-input').press('Escape');
    await expect(page.locator('#topbar')).not.toHaveClass(/finding/);
    expect(await lastCall(page, 'clear_find')).toEqual({ id: 'n1' });
    expect(await lastCall(page, 'activate_tab')).toEqual({ id: 'n1' });
    await expect(page.locator('#find-input')).toHaveValue('');
    await expect(page.locator('#find-count')).toHaveText('');
  });

  test('没有活动标签时提示不能查找', async ({ page }) => {
    await boot(page, h.emptySnapshot());
    await page.locator('[data-action="open-find"]').click();
    await expect(page.locator('#toasts .toast.info')).toContainText('没有打开的页面');
    await expect(page.locator('#topbar')).not.toHaveClass(/finding/);
  });
});

test.describe('站点权限弹窗', () => {
  test('按 origin 与类型展示，允许后调用 answer_permission', async ({ page }) => {
    await boot(page);
    await emit(page, 'permission-request', {
      token: 't1',
      kind: 'camera',
      origin: 'https://meet.example.com',
    });

    const prompt = page.locator('.perm-prompt');
    await expect(prompt).toBeVisible();
    await expect(prompt.locator('h3')).toHaveText('允许 meet.example.com 使用摄像头？');
    await expect(prompt.locator('p')).toContainText('页面将可以拍摄照片或视频');
    await expect(prompt.locator('[data-action="perm-allow"]')).toBeFocused();

    await prompt.locator('[data-action="perm-allow"]').click();
    await expect(prompt).toHaveCount(0);
    expect(await lastCall(page, 'answer_permission')).toEqual({ token: 't1', allow: true });
    expect(await lastCall(page, 'set_overlay')).toEqual({ open: false });
  });

  test('多个请求排队依次处理，拒绝后自动显示下一个', async ({ page }) => {
    await boot(page);
    await emit(page, 'permission-request', { token: 't1', kind: 'microphone', origin: 'https://rec.example.com' });
    await emit(page, 'permission-request', { token: 't2', kind: 'geolocation', origin: 'https://maps.example.com' });

    await expect(page.locator('.perm-prompt h3')).toHaveText('允许 rec.example.com 使用麦克风？');
    await page.locator('[data-action="perm-deny"]').click();
    await expect(page.locator('.perm-prompt h3')).toHaveText('允许 maps.example.com 使用位置信息？');
    await page.locator('[data-action="perm-allow"]').click();
    await expect(page.locator('.perm-prompt')).toHaveCount(0);

    const answers = await callsOf(page, 'answer_permission');
    expect(answers.map((c) => c.args)).toEqual([
      { token: 't1', allow: false },
      { token: 't2', allow: true },
    ]);
  });

  test('Escape 视为拒绝当前权限请求', async ({ page }) => {
    await boot(page);
    await emit(page, 'permission-request', { token: 't9', kind: 'camera', origin: 'http://localhost:3000' });
    await expect(page.locator('.perm-prompt h3')).toHaveText('允许 localhost:3000 使用摄像头？');
    await page.keyboard.press('Escape');
    await expect(page.locator('.perm-prompt')).toHaveCount(0);
    expect(await lastCall(page, 'answer_permission')).toEqual({ token: 't9', allow: false });
  });
});

test.describe('后端事件推送', () => {
  test('全屏状态切换 body 类名', async ({ page }) => {
    await boot(page);
    await emit(page, 'fullscreen-changed', true);
    await expect(page.locator('body')).toHaveClass(/fullscreen/);
    await emit(page, 'fullscreen-changed', false);
    await expect(page.locator('body')).not.toHaveClass(/fullscreen/);
  });

  test('ui-command 驱动地址栏、快速查找、AI 配置、查找、预算、下载、历史开关', async ({ page }) => {
    await boot(page, makeSnapshot(), { history: [] });

    await emit(page, 'ui-command', 'focus-address');
    await expect(page.locator('#omni-panel')).toBeVisible();
    await expect(page.locator('#addr')).toBeFocused();
    await page.keyboard.press('Escape');

    await emit(page, 'ui-command', 'quick-find');
    await expect(page.locator('#omni-panel')).toBeVisible();
    await expect(page.locator('#addr')).toBeFocused();
    await expect(page.locator('#addr')).toHaveValue('');
    await page.keyboard.press('Escape');

    await emit(page, 'ui-command', 'ai');
    await expect(page.locator('#ai-sheet')).toBeVisible();
    await emit(page, 'ui-command', 'ai');
    await expect(page.locator('#ai-sheet')).toHaveCount(0);

    await emit(page, 'ui-command', 'find');
    await expect(page.locator('#topbar')).toHaveClass(/finding/);
    await page.keyboard.press('Escape');

    await emit(page, 'ui-command', 'budget');
    await expect(page.locator('#budget-sheet')).toBeVisible();
    await emit(page, 'ui-command', 'budget');
    await expect(page.locator('#budget-sheet')).toHaveCount(0);

    await emit(page, 'ui-command', 'downloads');
    await expect(page.locator('.modal h2')).toHaveText('下载内容');
    await emit(page, 'ui-command', 'downloads');
    await expect(page.locator('.modal')).toHaveCount(0);

    await emit(page, 'ui-command', 'history');
    await expect(page.locator('.hist-modal')).toBeVisible();
    await emit(page, 'ui-command', 'history');
    await expect(page.locator('.hist-modal')).toHaveCount(0);
  });

  test('budget 事件更新预算摘要与顶栏内存胶囊', async ({ page }) => {
    await boot(page);
    const budget = makeSnapshot().budget;
    await emit(page, 'budget', { ...budget, total_mb: 777, loaded: 2, live: 1, warm: 1, cold: 0, archived: 2, cap: 9 });
    await expect(page.locator('.budget-chip .chip-mem')).toHaveText('777 MB');
    await expect(page.locator('.budget-chip .chip-load')).toHaveText('2 / 9 已加载');
    await expect(page.locator('.budget-chip .chip-sub')).toHaveText('活跃 1 · 温存 1 · 冷存 0 · 归档 2');
    await expect(page.locator('#mem-pill .mem-text')).toHaveText('777 MB');
  });
});
