// 生成品牌资产 internal/ui/static/brand/：每个品牌两个文件，同一条口径。
//
//   <Brand>-icon.svg      矢量（108 视口，Apple 本体 + 字形），OAuth 同意页显示应用身份
//   <Brand>-mail-128.png  128px 位图，圆角图标 + 烘进去的柔和阴影，邮件里用
//
// 源都是各产品**正在用的图标**，不重画：
//   auth              ← web/public/icon.svg（账号台左上角那张）
//   CalorieDiary      ← DiarySite/apps/calorie/icons/icon.svg
//   ExpenseDiary      ← DiarySite/apps/expense/icons/icon.svg
//   Shortener         ← Shortener/public/icons/icon.svg
//   EPassportForMikey ← EPassportForMikey/icons/icon.svg（由 line art 描出的矢量）
//
// 邮件只能吃 PNG（Gmail 剥离 SVG、Outlook Classic 不支持），而 box-shadow / filter 在
// Gmail、Outlook Classic、Yahoo 里都会被丢弃——阴影只能进图片。所以这张 128 的邮件图
// 带烘好的投影（macOS 模板比例：1% / 4% / 黑 30%），网页侧仍用 CSS 现画。
//
// 用法（仓库根目录）：node scripts/mail-logos.mjs
// 依赖 Auth/web 的 playwright（开发机与 CI 都有）。
import playwright from '../web/node_modules/playwright/index.js'
const { chromium } = playwright
import { execFileSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const outDir = join(root, 'internal/ui/static/brand')
const calorie = '/www/project/DiarySite/apps/calorie/icons/icon.svg'
const expense = '/www/project/DiarySite/apps/expense/icons/icon.svg'
const shortener = '/www/project/Shortener/public/icons/icon.svg'
const passport = '/www/project/EPassportForMikey/icons/icon.svg'

const jobs = [
  ['auth', readFileSync(join(root, 'web/public/icons/icon.svg'), 'utf8')],
  ['CalorieDiary', readFileSync(calorie, 'utf8')],
  ['ExpenseDiary', readFileSync(expense, 'utf8')],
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

execFileSync('python3', [join(root, 'scripts/add-shadow.py'), outDir], { stdio: 'inherit' })

