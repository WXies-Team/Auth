// 生成邮件模板用的品牌 logo（internal/ui/static/brand/*.png）。
//
// 口径：**从各产品真实使用的图标复制/栅格化**，不再由 genicons 另画一版。
//   auth              ← web/public/favicon.svg（账号台左上角那张）
//   CalorieDiary      ← DiarySite/index.html 的 #sq-bg + #i-flame（下载页卡片图标）
//   ExpenseDiary      ← DiarySite/index.html 的 #sq-bg + #i-receipt
//   Shortener         ← Shortener/public/favicon.svg（管理页左上角那张）
//   EPassportForMikey ← EPassportForMikey/resource/images/favicon/favicon.png（原样复制）
//
// 用法（仓库根目录）：node scripts/mail-logos.mjs
// 依赖 Auth/web 的 playwright（开发机与 CI 都有）。
import playwright from '../web/node_modules/playwright/index.js'
const { chromium } = playwright
import { readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { execFileSync } from 'node:child_process'
import { dirname, join } from 'node:path'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const outDir = join(root, 'internal/ui/static/brand')
const diary = '/www/project/DiarySite/index.html'
const shortener = '/www/project/Shortener/public/favicon.svg'
const passport = '/www/project/EPassportForMikey/resource/images/favicon/favicon.png'

function symbol(html, id) {
  const re = new RegExp(`<symbol id="${id}"[\\s\\S]*?</symbol>`)
  const block = html.match(re)?.[0]
  if (!block) throw new Error(`DiarySite 缺 symbol #${id}`)
  const paths = [...block.matchAll(/<path d="([^"]+)"/g)].map((m) => m[1])
  return paths
}

function gradient(html) {
  const g = html.match(/<linearGradient id="app-grad"[\s\S]*?<\/linearGradient>/)?.[0]
  if (!g) throw new Error('DiarySite 缺 #app-grad')
  const stops = [...g.matchAll(/stop-color="([^"]+)"/g)].map((m) => m[1])
  return stops
}

function diaryIcon(sqPath, glyphPaths, stops) {
  const glyph = glyphPaths
    .map((d) => `<path d="${d}"/>`)
    .join('')
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 108 108" width="128" height="128">
  <defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0" stop-color="${stops[0]}"/><stop offset="1" stop-color="${stops[1]}"/>
  </linearGradient></defs>
  <path d="${sqPath}" fill="url(#g)"/>
  <g transform="translate(20 20) scale(2.8333333)" fill="none" stroke="#FFFFFF" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${glyph}</g>
</svg>`
}

const html = readFileSync(diary, 'utf8')
const sq = symbol(html, 'sq-bg')[0]
const stops = gradient(html)
const jobs = [
  ['auth-v1.png', 'file', join(root, 'web/public/favicon.svg')],
  ['CalorieDiary-v1.png', 'svg', diaryIcon(sq, symbol(html, 'i-flame'), stops)],
  ['ExpenseDiary-v1.png', 'svg', diaryIcon(sq, symbol(html, 'i-receipt'), stops)],
  ['Shortener-v1.png', 'file', shortener],
]

const browser = await chromium.launch()
const page = await browser.newPage({ viewport: { width: 128, height: 128 }, deviceScaleFactor: 1 })
for (const [name, kind, src] of jobs) {
  if (kind === 'file') {
    const svg = readFileSync(src, 'utf8')
    await page.setContent(
      `<html><body style="margin:0;background:transparent">${svg.replace(/<svg /, '<svg width="128" height="128" ')}</body></html>`,
    )
  } else {
    await page.setContent(`<html><body style="margin:0;background:transparent">${src}</body></html>`)
  }
  await page.locator('svg').screenshot({ path: join(outDir, name), omitBackground: true })
  console.log('写入', join('internal/ui/static/brand', name))
}
await browser.close()

// 邮件里展示的品牌标记补一层柔和外阴影（白色底与浅色卡片会融在一起）。
// 站点 favicon / 启动图标不套这层：平台会自己加阴影，烘进去会双重化。
execFileSync('python3', [join(root, 'scripts/add-shadow.py'), outDir], { stdio: 'inherit' })

// 奇奇岛：源图是 512 的站点 favicon，按其它品牌同样的 128 邮件尺寸落盘（文件名也统一成 -v1）
execFileSync('magick', [passport, '-resize', '128x128', join(outDir, 'EPassportForMikey-v1.png')], { stdio: 'inherit' })
console.log('EPassportForMikey/resource/images/favicon/favicon.png → /brand/EPassportForMikey-v1.png (128)')
