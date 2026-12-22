const { defineConfig } = require('@playwright/test');

/*
 * Functional tests drive the real app/ui files through a mocked __TAURI__
 * bridge. They use the system Google Chrome (`channel: 'chrome'`) instead of a
 * Playwright-managed browser download: Chrome is installed on dev machines and
 * on GitHub's ubuntu-latest runners.
 */
module.exports = defineConfig({
  testDir: './tests/ui',
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 1 : 0,
  workers: process.env.CI ? 2 : undefined,
  reporter: process.env.CI ? [['list'], ['html', { open: 'never' }]] : 'list',
  timeout: 30_000,
  expect: { timeout: 5_000 },
  use: {
    baseURL: 'http://127.0.0.1:4173',
    channel: process.env.PLAYWRIGHT_CHANNEL || 'chrome',
    headless: true,
    viewport: { width: 1280, height: 800 },
    // Keep local runs light; CI keeps failure traces for debugging.
    trace: process.env.CI ? 'retain-on-failure' : 'off',
  },
  webServer: {
    command: 'node tests/ui/server.mjs',
    url: 'http://127.0.0.1:4173/index.html',
    reuseExistingServer: !process.env.CI,
    timeout: 15_000,
  },
});
