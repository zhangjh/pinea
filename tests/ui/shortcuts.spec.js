const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, lastCall, callsOf, settle } = h;

test.describe('外壳快捷键（Windows/Linux 路径）', () => {
  test('Ctrl+T 新建，Ctrl+W 关闭当前标签，Ctrl+Shift+T 恢复关闭', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+t');
    await expect.poll(async () => callsOf(page, 'new_tab')).toHaveLength(1);
    await expect(page.locator('#startpage')).not.toHaveClass(/hidden/);

    await page.locator('.sp-row').first().click();
    await expect(page.locator('.tab-row.active')).toHaveAttribute('data-id', 'n1');

    await page.keyboard.press('Control+w');
    await expect.poll(async () => lastCall(page, 'close_tab')).toEqual({ id: 'n1' });
    await expect(page.locator('.tab-row[data-id="n1"]')).toHaveCount(0);

    await page.keyboard.press('Control+Shift+t');
    await expect.poll(async () => lastCall(page, 'menu_action')).toEqual({ id: 'reopen_closed' });
  });

  test('导航、刷新与收藏快捷键分发到本地命令或 menu_action', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+d');
    await page.keyboard.press('Control+r');
    await page.keyboard.press('Control+Shift+r');
    await page.keyboard.press('Control+[');
    await page.keyboard.press('Control+]');

    await expect
      .poll(async () => (await callsOf(page, 'menu_action')).map((c) => c.args.id))
      .toEqual(['bookmark', 'hard_reload']);
    expect(await lastCall(page, 'reload')).toEqual({ id: 'n1' });
    expect(await lastCall(page, 'go_back')).toEqual({ id: 'n1' });
    expect(await lastCall(page, 'go_forward')).toEqual({ id: 'n1' });
  });

  test('Ctrl+B/J/H/F/K/L 打开对应面板', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+b');
    await expect(page.locator('body')).toHaveClass(/collapsed/);
    expect(await lastCall(page, 'set_sidebar')).toEqual({ collapsed: true });

    await page.keyboard.press('Control+j');
    await expect(page.locator('.modal h2')).toHaveText('下载内容');
    await page.keyboard.press('Escape');
    await expect(page.locator('.modal')).toHaveCount(0);

    await page.keyboard.press('Control+h');
    await expect(page.locator('.hist-modal')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.locator('.hist-modal')).toHaveCount(0);

    await page.keyboard.press('Control+f');
    await expect(page.locator('#topbar')).toHaveClass(/finding/);
    await page.keyboard.press('Escape');
    await expect(page.locator('#topbar')).not.toHaveClass(/finding/);

    await page.keyboard.press('Control+k');
    await expect(page.locator('#omni-panel')).toBeVisible();
    await expect(page.locator('#addr')).toBeFocused();
    await expect(page.locator('#addr')).toHaveValue('');
    await page.keyboard.press('Escape');
    await expect(page.locator('#omni-panel')).toHaveCount(0);

    await page.keyboard.press('Control+l');
    await expect(page.locator('#addr')).toBeFocused();
    await expect(page.locator('#omni-panel')).toBeVisible();
  });

  test('数字切标签、全屏、预算、打印与开发者工具走 menu_action', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+1');
    await page.keyboard.press('Control+9');
    await page.keyboard.press('F11');
    await page.keyboard.press('Control+Shift+f');
    await page.keyboard.press('Control+Shift+m');
    await page.keyboard.press('Control+p');
    await page.keyboard.press('Control+Alt+i');

    await expect
      .poll(async () => (await callsOf(page, 'menu_action')).map((c) => c.args.id))
      .toEqual(['tab_1', 'tab_9', 'toggle_fullscreen', 'toggle_fullscreen', 'budget', 'print', 'toggle_devtools']);
  });

  test('缩放快捷键作用于当前标签并显示缩放比例', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+=');
    await expect.poll(async () => lastCall(page, 'zoom_step')).toEqual({ id: 'n1', delta: 0.1 });
    await expect(page.locator('.zoom-pill')).toHaveText('110%');

    await page.keyboard.press('Control+-');
    await expect.poll(async () => lastCall(page, 'zoom_step')).toEqual({ id: 'n1', delta: -0.1 });
    await expect(page.locator('.zoom-pill')).toHaveCount(0);

    await page.keyboard.press('Control+0');
    await expect.poll(async () => lastCall(page, 'zoom_step')).toEqual({ id: 'n1', delta: 0 });
  });

  test('起始页无活动标签时缩放走外壳 zoom_shell（回归）', async ({ page }) => {
    await boot(page, h.emptySnapshot());
    await page.keyboard.press('Control+=');
    await expect.poll(async () => lastCall(page, 'zoom_shell')).toEqual({ delta: 0.1 });
    expect(await callsOf(page, 'zoom_step')).toEqual([]);
  });

  test('按住重复的关闭键不会连续关闭标签，输入法组合期间不触发快捷键', async ({ page }) => {
    await boot(page);
    await page.evaluate(() => {
      const fire = (init) =>
        document.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init }));
      fire({ key: 'w', code: 'KeyW', ctrlKey: true, repeat: true });
      fire({ key: 't', code: 'KeyT', ctrlKey: true, isComposing: true });
    });
    await settle(page);
    expect(await callsOf(page, 'close_tab')).toEqual([]);
    expect(await callsOf(page, 'new_tab')).toEqual([]);

    await page.keyboard.press('Control+w');
    await expect.poll(async () => callsOf(page, 'close_tab')).toHaveLength(1);
  });
});
