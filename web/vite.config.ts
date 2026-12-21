import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import path from 'node:path'

// public/ 下不会被 Vite 改名的资源：按内容哈希（md5 前 8 位）生成版本号。
// CSS/JS 走构建产物自带哈希的文件名；这里管图标、manifest 与 theme.js。
const hash = (...files: string[]) =>
  createHash('md5').update(files.map((f) => readFileSync(path.resolve(__dirname, f))).join('')).digest('hex').slice(0, 8)
const ICON_V = hash(
  'public/favicon.ico',
  'public/apple-touch-icon.png',
  'public/icons/icon.svg',
  'public/icons/icon-192.png',
  'public/icons/icon-512.png',
  'public/icons/icon-mask.png',
)
const THEME_V = hash('public/theme.js')

export default defineConfig({
  define: {
    __ICON_V__: JSON.stringify(ICON_V),
    __THEME_V__: JSON.stringify(THEME_V),
  },
  plugins: [
    react(),
    tailwindcss(),
    {
      name: 'html-asset-version',
      transformIndexHtml: (html) => html.replaceAll('__ICON_V__', ICON_V).replaceAll('__THEME_V__', THEME_V),
    },
  ],
  resolve: { alias: { '@': path.resolve(__dirname, './src') } },
  build: {
    outDir: '../internal/ui/dist',
    emptyOutDir: true,
    sourcemap: false,
    target: 'es2022',
    rollupOptions: {
      output: {
        codeSplitting: {
          groups: [
            { name: 'react', test: /node_modules[\\/](react|react-dom|react-router-dom)[\\/]/ },
            { name: 'query', test: /node_modules[\\/]@tanstack[\\/]react-query[\\/]/ },
          ],
        },
      },
    },
  },
  server: {
    port: 5173,
    proxy: {
      '/web': { target: 'http://127.0.0.1:8868', changeOrigin: true },
      '/api': { target: 'http://127.0.0.1:8868', changeOrigin: true },
      '/admin': { target: 'http://127.0.0.1:8868', changeOrigin: true },
      '/webauthn': { target: 'http://127.0.0.1:8868', changeOrigin: true },
      '/oauth': { target: 'http://127.0.0.1:8868', changeOrigin: true },
    },
  },
})
