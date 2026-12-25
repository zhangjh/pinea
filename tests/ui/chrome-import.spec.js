const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, callsOf } = h;

test.describe('从 Chrome 导入书签与历史', () => {
  test('检测到 Chrome 时展示条数，点击后执行导入并提示结果', async ({ page }) => {
    await boot(page, h.makeSnapshot(), {
      chromeImport: { found: true, profiles: 2, bookmarks: 42, roots: ['/chrome'] },
    });
    await page.locator('[data-action="open-settings"]').click();

    const card = page.locator('#s-import-card');
    await expect(card.locator('.b-card-title')).toContainText('从 Chrome 导入');
    await expect(card.locator('.b-note')).toContainText('检测到 2 个配置文件、42 条书签');

    const btn = card.locator('[data-action="chrome-import"]');
    await expect(btn).toHaveText('开始导入');
    await btn.click();

    await expect.poll(async () => (await callsOf(page, 'chrome_import_run')).length).toBe(1);
    const toast = page.locator('.toast.success');
    await expect(toast.locator('.toast-title')).toHaveText('Chrome 数据导入完成');
    await expect(toast.locator('.toast-text')).toContainText('已导入 10 个书签、120 条历史');
    await expect(toast.locator('.toast-text')).toContainText('跳过 10 条');
  });

  test('可导入数据为 0 时明确提示，而不是假装成功', async ({ page }) => {
    await boot(page, h.makeSnapshot(), {
      chromeReport: {
        profiles: 1,
        bookmarks: 0,
        skipped_bookmarks: 0,
        history: 0,
        skipped_history: 0,
        warnings: [],
      },
    });
    await page.locator('[data-action="open-settings"]').click();
    await page.locator('[data-action="chrome-import"]').click();

    const toast = page.locator('.toast.info');
    await expect(toast.locator('.toast-title')).toHaveText('没有可导入的数据');
  });

  test('未检测到 Chrome 时说明情况，仍可从书签文件导入', async ({ page }) => {
    await boot(page, h.makeSnapshot(), {
      chromeImport: { found: false, profiles: 0, bookmarks: 0, roots: [] },
    });
    await page.locator('[data-action="open-settings"]').click();

    const card = page.locator('#s-import-card');
    await expect(card.locator('.sl').first()).toHaveText('未检测到 Chrome');
    await expect(card.locator('[data-action="chrome-import"]')).toHaveCount(0);
    await expect(card.locator('label[for="bm-file-input"]')).toHaveText('选择文件');
    await expect(card.locator('#bm-file-input')).toHaveCount(1);
  });

  test('没有 Chrome 时可导入导出的书签 HTML 文件', async ({ page }) => {
    await boot(page, h.makeSnapshot(), {
      chromeImport: { found: false, profiles: 0, bookmarks: 0, roots: [] },
      bookmarkReport: {
        profiles: 0,
        bookmarks: 3,
        skipped_bookmarks: 1,
        history: 0,
        skipped_history: 0,
        warnings: [],
      },
    });
    await page.locator('[data-action="open-settings"]').click();

    const html = '<DL><p><DT><A HREF="https://react.dev/">React</A></DL><p>';
    await page.locator('#bm-file-input').setInputFiles({
      name: 'bookmarks.html',
      mimeType: 'text/html',
      buffer: Buffer.from(html),
    });

    const calls = await callsOf(page, 'chrome_import_html');
    await expect.poll(() => calls.length).toBe(1);
    expect(calls[0].args.html).toContain('https://react.dev/');

    const toast = page.locator('.toast.success');
    await expect(toast.locator('.toast-title')).toHaveText('书签文件导入完成');
    await expect(toast.locator('.toast-text')).toContainText('已导入 3 个书签');
  });

  test('macOS 拒绝读取时提供打开系统设置的引导按钮', async ({ page }) => {
    await boot(page, h.makeSnapshot({ platform: 'macos' }), {
      chromeImport: { found: false, profiles: 0, bookmarks: 0, roots: [], denied: true },
    });
    await page.locator('[data-action="open-settings"]').click();

    const card = page.locator('#s-import-card');
    await expect(card.locator('.sl').first()).toHaveText('无法读取 Chrome 数据');
    await expect(card.locator('.b-note')).toContainText('完全磁盘访问权限');
    await expect(card.locator('[data-action="chrome-import"]')).toHaveCount(0);

    const guide = card.locator('[data-action="open-full-disk-access"]');
    await expect(guide).toHaveText('打开系统设置');
    await guide.click();
    await expect.poll(async () => (await callsOf(page, 'open_full_disk_access')).length).toBe(1);
    await expect(page.locator('.toast.info .toast-title')).toHaveText('已打开系统设置');
  });

  test('非 macOS 拒绝读取时不提供系统设置按钮', async ({ page }) => {
    await boot(page, h.makeSnapshot({ platform: 'windows' }), {
      chromeImport: { found: false, profiles: 0, bookmarks: 0, roots: [], denied: true },
    });
    await page.locator('[data-action="open-settings"]').click();

    const card = page.locator('#s-import-card');
    await expect(card.locator('.sl').first()).toHaveText('无法读取 Chrome 数据');
    await expect(card.locator('[data-action="open-full-disk-access"]')).toHaveCount(0);
  });

  test('无痕工作区不提供导入入口，也不探测本机 Chrome', async ({ page }) => {
    await boot(page, h.incognitoSnapshot());
    await page.locator('[data-action="open-settings"]').click();

    const card = page.locator('#s-import-card');
    await expect(card.locator('.sl')).toHaveText('无痕工作区不可导入');
    await expect(card.locator('[data-action="chrome-import"]')).toHaveCount(0);
    expect(await callsOf(page, 'chrome_import_probe')).toEqual([]);
  });
});
