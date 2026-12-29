const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, lastCall } = h;

test.describe('快速查找（地址栏统一入口）', () => {
  test('Ctrl+K 清空并聚焦地址栏，列出最近标签与命令', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+k');

    await expect(page.locator('#omni-panel')).toBeVisible();
    await expect(page.locator('#addr')).toBeFocused();
    await expect(page.locator('#addr')).toHaveValue('');
    await expect(page.locator('#omni-list .list-label').first()).toHaveText('最近标签');
    await expect(page.locator('#omni-list .list-item', { hasText: 'Example Domain' })).toBeVisible();
    await expect(page.locator('#omni-list .list-item', { hasText: '新建标签页' })).toBeVisible();
    await expect(page.locator('#omni-list .list-item', { hasText: '设置' })).toBeVisible();
    await expect(page.locator('#omni-list .list-item', { hasText: 'AI 助手' })).toBeVisible();
    await expect(page.locator('#omni-list .list-item.sel')).toHaveCount(1);
  });

  test('再次 Ctrl+K 清空已输入内容并恢复完整列表', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+k');
    await page.locator('#addr').fill('维基');
    await expect(page.locator('#omni-list .list-item', { hasText: '维基百科' })).toBeVisible();

    await page.keyboard.press('Control+k');
    await expect(page.locator('#addr')).toHaveValue('');
    await expect(page.locator('#omni-list .list-item', { hasText: 'Example Domain' })).toBeVisible();
    await expect(page.locator('#omni-list .list-item', { hasText: '设置' })).toBeVisible();
  });

  test('过滤并执行「设置」命令打开设置页', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+k');
    await page.locator('#addr').fill('设置');

    const cmd = page.locator('#omni-list .list-item', { hasText: '字号、搜索引擎、同步与默认浏览器' });
    await expect(cmd).toBeVisible();
    await expect(page.locator('#omni-list .list-item')).toHaveCount(2);
    await cmd.click();

    await expect(page.locator('#settings-sheet')).toBeVisible();
    await expect(page.locator('#omni-panel')).toHaveCount(0);
    await expect(page.locator('#addr')).not.toBeFocused();
  });

  test('过滤并执行「AI 助手」命令打开 AI 配置浮层', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+k');
    await page.locator('#addr').fill('AI 助手');

    const cmd = page.locator('#omni-list .list-item', { hasText: '配置模型、API Key 与查看用量' });
    await expect(cmd).toBeVisible();
    await cmd.click();

    await expect(page.locator('#ai-sheet')).toBeVisible();
    await expect(page.locator('#omni-panel')).toHaveCount(0);
  });

  test('搜索标签并回车切换', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+k');
    await page.locator('#addr').fill('维基');

    const tab = page.locator('#omni-list .list-item', { hasText: '维基百科' });
    await expect(tab).toBeVisible();
    await expect(tab.locator('.badge-state')).toHaveText('冷存');
    await page.locator('#addr').press('ArrowDown');
    await page.locator('#addr').press('Enter');

    expect(await lastCall(page, 'activate_tab')).toEqual({ id: 'n3' });
    await expect(page.locator('#omni-panel')).toHaveCount(0);
    await expect(page.locator('.tab-row.active')).toHaveAttribute('data-id', 'n3');
  });

  test('执行「新建标签页」命令', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+k');
    await page.locator('#addr').fill('新建');
    await expect(page.locator('#omni-list .list-item', { hasText: '回到起始页，开始新的浏览' })).toBeVisible();
    await page.locator('#addr').press('ArrowDown');
    await page.locator('#addr').press('Enter');

    expect(await lastCall(page, 'new_tab')).toEqual({});
    await expect(page.locator('#startpage')).not.toHaveClass(/hidden/);
    await expect(page.locator('#omni-panel')).toHaveCount(0);
  });

  test('Escape 与点击遮罩关闭面板', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+k');
    await expect(page.locator('#omni-panel')).toBeVisible();
    await page.locator('#addr').press('Escape');
    await expect(page.locator('#omni-panel')).toHaveCount(0);
    expect(await lastCall(page, 'set_overlay')).toEqual({ open: false });

    await page.keyboard.press('Control+k');
    await expect(page.locator('#omni-panel')).toBeVisible();
    await page.locator('.overlay-backdrop').click({ position: { x: 40, y: 400 } });
    await expect(page.locator('#omni-panel')).toHaveCount(0);
  });
});
