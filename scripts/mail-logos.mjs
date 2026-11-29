// 生成品牌资产 internal/ui/static/brand/：每个品牌两个文件，同一条口径。
//
//   <Brand>-icon.svg      矢量（108 视口，超椭圆 84% + 字形 54%），OAuth 同意页显示应用身份
//   <Brand>-mail-128.png  128px 位图，圆角图标 + 烘进去的柔和阴影，邮件里用
//
// 源都是各产品**正在用的图标**，不重画：
//   auth              ← web/public/icon.svg（账号台左上角那张）
//   CalorieDiary      ← DiarySite/index.html 的 #sq-bg + #i-flame
//   ExpenseDiary      ← DiarySite/index.html 的 #sq-bg + #i-receipt
//   Shortener         ← Shortener/public/icon.svg
//   EPassportForMikey ← EPassportForMikey/icon.svg（由 line art 描出的矢量）
//
// 邮件只能吃 PNG：Gmail 剥离 SVG、Outlook Classic 不支持，两家也都不认 CSS filter，
// 所以位图上的阴影是烘死的；网页那边用 icon.svg + CSS drop-shadow，不再烘。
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
const shortener = '/www/project/Shortener/public/icon.svg'
const passport = '/www/project/EPassportForMikey/icon.svg'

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

function diaryIcon(sqPath, glyphPaths, stops, label) {
  const glyph = glyphPaths
    .map((d) => `<path d="${d}"/>`)
    .join('')
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 108 108" role="img" aria-label="${label}">
  <title>${label}</title>
  <defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0" stop-color="${stops[0]}"/><stop offset="1" stop-color="${stops[1]}"/>
  </linearGradient></defs>
  <path d="${sqPath}" fill="url(#g)"/>
  <g transform="translate(20 20) scale(2.8333333)" fill="none" stroke="#FFFFFF" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${glyph}</g>
</svg>
`
}

const html = readFileSync(diary, 'utf8')
const sq = symbol(html, 'sq-bg')[0]
const stops = gradient(html)
const jobs = [
  ['auth', readFileSync(join(root, 'web/public/icon.svg'), 'utf8')],
  ['CalorieDiary', diaryIcon(sq, symbol(html, 'i-flame'), stops, '热量日记')],
  ['ExpenseDiary', diaryIcon(sq, symbol(html, 'i-receipt'), stops, '开支日记')],
  ['Shortener', readFileSync(shortener, 'utf8')],
  ['EPassportForMikey', readFileSync(passport, 'utf8')],
]

const browser = await chromium.launch()
const page = await browser.newPage({ viewport: { width: 128, height: 128 }, deviceScaleFactor: 1 })
for (const [name, raw] of jobs) {
  // 去掉源文件开头的说明注释：邮件/同意页只吃图形，注释会让 <svg 不再是首字节
  const svg = raw.replace(/^\s*<!--[\s\S]*?-->\s*/, '')
  writeFileSync(join(outDir, `${name}-icon.svg`), svg)
  await page.setContent(
    `<html><body style="margin:0;background:transparent">${svg.replace(/<svg([^>]*)>/, (m, attrs) => `<svg${attrs.replace(/\s(width|height)="[^"]*"/g, '')} width="128" height="128">`)}</body></html>`,
  )
  await page.locator('svg').screenshot({ path: join(outDir, `${name}-mail-128.png`), omitBackground: true })
  console.log('写入', join('internal/ui/static/brand', `${name}-icon.svg`), '+', `${name}-mail-128.png`)
}
await browser.close()

// 邮件里的位图补一层柔和外阴影（白色底与浅色卡片会融在一起）。网页那边不烘，
// 由 CSS drop-shadow 现画。
execFileSync('python3', [join(root, 'scripts/add-shadow.py'), outDir], { stdio: 'inherit' })
