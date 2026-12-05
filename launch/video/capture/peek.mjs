// Quick look at the mock UI: unlock and screenshot the current app.
import puppeteer from 'puppeteer-core';
const url = process.env.JL_URL || 'http://127.0.0.1:5461/';
const out = process.argv[2] || '/tmp/jl-peek.png';
const browser = await puppeteer.launch({
  executablePath: '/usr/bin/google-chrome', headless: 'new',
  args: ['--no-sandbox', '--disable-gpu', '--disable-extensions', '--no-first-run', '--user-data-dir=/tmp/jl-chrome-peek'],
  defaultViewport: { width: 1600, height: 1000, deviceScaleFactor: 1 },
});
const page = await browser.newPage();
page.on('pageerror', e => console.error('pageerror', e.message));
await page.goto(url, { waitUntil: 'networkidle2' });
await page.waitForSelector('input[type=password]', { timeout: 30000 });
await page.type('input[type=password]', 'jatayu');
await page.keyboard.press('Enter');
await new Promise(r => setTimeout(r, 2500));
await page.screenshot({ path: out });
console.log(await page.evaluate(() => [...document.querySelectorAll('button')].map(b => b.textContent.trim()).filter(Boolean).slice(0, 40).join(' | ')));
await browser.close();
