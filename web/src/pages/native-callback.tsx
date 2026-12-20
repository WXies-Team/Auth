import { useState } from 'react'
import { useParams, useSearchParams } from 'react-router-dom'
import { AuthLayout } from '@/components/layout/app-shell'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'

export default function NativeCallback() {
  const { app, platform } = useParams()
  const [params] = useSearchParams()
  const [notice, setNotice] = useState('')
  const name = app === 'ExpenseDiary' ? '开支日记' : app === 'CalorieDiary' ? '热量日记' : ''
  const pkg = app === 'ExpenseDiary' ? 'cn.horatio.expensediary' : app === 'CalorieDiary' ? 'cn.horatio.caloriediary' : ''
  const desktop = platform === 'desktop'
  const android = platform === 'android' && pkg !== ''
  const valid = name && !params.has('error') && params.get('state') &&
    /^[\w-]{43}$/.test(params.get('code') ?? '') && !window.location.hash
  const current = window.location.href
  // Chrome Android 的显式包名 Intent：App Links 校验尚未刷新时，用户点一次即可把同一条回调 URL 交给目标 App。
  // 不自动跳转，必须由用户手势触发；兜底回当前页，避免未安装应用时跳到商店或空白页。
  const openApp = android
    ? `intent://${window.location.host}${window.location.pathname}${window.location.search}#Intent;scheme=https;package=${pkg};S.browser_fallback_url=${encodeURIComponent(current)};end`
    : current
  async function copy() {
    try {
      await navigator.clipboard.writeText(window.location.href)
      setNotice('已复制，请立即切回应用粘贴。')
    } catch {
      setNotice('请手动复制浏览器地址栏中的完整地址。')
    }
  }
  return (
    <AuthLayout>
      <Card>
        <CardHeader>
          <CardTitle>{valid ? `返回${name}完成登录` : '登录未完成'}</CardTitle>
          <CardDescription>
            {!valid ? '请回到应用重新发起登录。' : desktop
              ? '复制回跳地址，60 秒内粘贴到应用的账号页。地址包含一次性授权码，请勿分享。'
              : android
                ? '授权已完成。请点击下方按钮返回应用；若系统尚未完成链接校验，更新或重新安装应用后即可自动返回。'
                : '如果应用没有自动打开，请从应用重新发起登录。'}
          </CardDescription>
        </CardHeader>
        {valid && desktop && (
          <CardContent className="space-y-3">
            <Button className="w-full" onClick={copy}>复制回跳地址</Button>
            <p role="status" className="text-sm">{notice}</p>
          </CardContent>
        )}
        {valid && android && (
          <CardContent className="space-y-3">
            <Button className="w-full" asChild>
              <a href={openApp}>打开{name}</a>
            </Button>
            <p className="text-muted-foreground text-xs">
              一次性授权码 60 秒内有效，请直接点击按钮。若仍停留在浏览器，请更新或重新安装应用后重试。
            </p>
          </CardContent>
        )}
      </Card>
    </AuthLayout>
  )
}
