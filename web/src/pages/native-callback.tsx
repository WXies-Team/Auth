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
  const desktop = platform === 'desktop'
  const valid = name && !params.has('error') && params.get('state') &&
    /^[\w-]{43}$/.test(params.get('code') ?? '') && !window.location.hash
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
              : '如果应用没有自动打开，请检查系统是否允许应用打开支持的链接，再从应用重新登录。'}
          </CardDescription>
        </CardHeader>
        {valid && desktop && (
          <CardContent className="space-y-3">
            <Button className="w-full" onClick={copy}>复制回跳地址</Button>
            <p role="status" className="text-sm">{notice}</p>
          </CardContent>
        )}
      </Card>
    </AuthLayout>
  )
}
