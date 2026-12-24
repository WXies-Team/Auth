import * as React from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link, useSearchParams } from 'react-router-dom'
import { CircleCheck, Loader2, ShieldAlert } from 'lucide-react'
import { api } from '@/lib/api'
import { AuthLayout } from '@/components/layout/auth-layout'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Skeleton } from '@/components/ui/skeleton'
import { useLoadingSkeleton } from '@/lib/use-loading'

export default function DeleteCancelPage() {
  const [params] = useSearchParams()
  const token = params.get('token') ?? ''
  const [busy, setBusy] = React.useState(false)
  const [done, setDone] = React.useState(false)
  const [error, setError] = React.useState('')

  const info = useQuery({
    queryKey: ['delete-cancel-info', token],
    queryFn: () => api.get<{ email: string }>(`/web/delete-cancel/info?token=${encodeURIComponent(token)}`, { reauth: false }),
    retry: false,
    enabled: !!token,
  })
  const infoSkeleton = useLoadingSkeleton(info.isLoading)

  async function cancel() {
    setBusy(true)
    setError('')
    try {
      await api.post('/web/delete-cancel', { token }, { reauth: false })
      setDone(true)
    } catch (err) {
      setError(err instanceof Error ? err.message : '撤销失败，请重试')
    } finally {
      setBusy(false)
    }
  }

  return (
    <AuthLayout>
      <Card>
        <CardHeader>
          <CardTitle className="text-xl">撤销注销申请</CardTitle>
          {!done &&
            (infoSkeleton ? (
              <Skeleton className="h-5 w-2/3" />
            ) : info.data ? (
              <CardDescription>确认保留账号 {info.data.email}？</CardDescription>
            ) : null)}
        </CardHeader>
        <CardContent className="space-y-4">
          {!token ? (
            <Alert variant="destructive">
              <AlertDescription>链接缺少凭证，请从注销确认邮件重新打开。</AlertDescription>
            </Alert>
          ) : done ? (
            <div className="space-y-3">
              <Alert variant="success">
                <CircleCheck className="size-4" />
                <AlertDescription>注销申请已撤销，账号可正常登录。</AlertDescription>
              </Alert>
              <Button className="w-full" asChild>
                <Link to="/web/login">登录</Link>
              </Button>
            </div>
          ) : infoSkeleton ? (
            <div aria-busy="true" className="space-y-4">
              {/* Alert warning：rounded-lg border px-4 py-3 + 16px 图标 + text-sm 两行文案 */}
              <div className="rounded-lg border px-4 py-3">
                <div className="grid grid-cols-[16px_1fr] items-start gap-x-3">
                  <Skeleton className="mt-0.5 size-4 rounded-full" />
                  <div className="min-w-0">
                    <Skeleton className="h-5 w-full" />
                    <Skeleton className="h-5 w-2/3" />
                  </div>
                </div>
              </div>
              <Skeleton className="h-10 w-full sm:h-9" />
            </div>
          ) : info.error ? (
            <div className="space-y-3">
              <Alert variant="destructive">
                <ShieldAlert className="size-4" />
                <AlertDescription>{info.error.message}</AlertDescription>
              </Alert>
              <Button variant="outline" className="w-full" asChild>
                <Link to="/web/login">返回登录</Link>
              </Button>
            </div>
          ) : (
            <>
              {error && (
                <Alert variant="destructive">
                  <AlertDescription>{error}</AlertDescription>
                </Alert>
              )}
              <Alert variant="warning">
                <ShieldAlert className="size-4" />
                <AlertDescription>
                  撤销后账号与各应用中的数据都会保留；7 天宽限期过后就不能再撤销了。
                </AlertDescription>
              </Alert>
              <Button className="w-full" onClick={cancel} disabled={busy}>
                {busy && <Loader2 className="motion-safe:animate-spin" />} 撤销注销申请
              </Button>
            </>
          )}
        </CardContent>
      </Card>
    </AuthLayout>
  )
}
