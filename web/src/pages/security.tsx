import * as React from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { toast } from 'sonner'
import { Download, Loader2, Printer, RefreshCw, ShieldCheck, ShieldOff, TriangleAlert } from 'lucide-react'
import { api } from '@/lib/api'
import { useTotp } from '@/lib/queries'
import type { TrustedDevice } from '@/lib/types'
import type { TOTPSetup } from '@/lib/types'
import { dateTime, relativeTime } from '@/lib/format'
import { PageHeader } from '@/components/ui/page-header'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Badge } from '@/components/ui/badge'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { OtpInput } from '@/components/ui/otp-input'
import { Progress } from '@/components/ui/progress'
import { BadgeSkeleton, ButtonSkeleton, Skeleton } from '@/components/ui/skeleton'
import { LoadError } from '@/components/ui/load-error'
import { useLoadingSkeleton } from '@/lib/use-loading'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { CopyButton } from '@/components/ui/copy-button'
import { Checkbox } from '@/components/ui/checkbox'
import { Separator } from '@/components/ui/separator'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { ConfirmDialog } from '@/components/ui/confirm-dialog'

type CodeAction = 'disable' | 'regenerate' | null

function StatusCardSkeleton() {
  return (
    <Card aria-hidden="true">
      <CardHeader>
        <Skeleton className="h-4 w-20" />
        <Skeleton className="h-5 w-3/5" />
      </CardHeader>
      <CardContent className="space-y-4">
        <div className="space-y-2">
          <div className="flex items-center justify-between gap-3">
            <Skeleton className="h-5 w-24" />
            <Skeleton className="h-5 w-12" />
          </div>
          <Skeleton className="h-2 w-full rounded-full" />
        </div>
        <div className="flex flex-wrap gap-2">
          <ButtonSkeleton className="w-36" />
          <ButtonSkeleton className="w-32" />
        </div>
      </CardContent>
    </Card>
  )
}

function TrustedDevicesSkeleton({ rows = 1 }: { rows?: number }) {
  return (
    <div aria-hidden="true" className="divide-y">
      {Array.from({ length: rows }).map((_, i) => (
        <div key={i} className="flex flex-wrap items-center gap-3 px-4 py-4 sm:px-6">
          <Skeleton className="size-9 shrink-0 rounded-md" />
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-2">
              <Skeleton className="h-5 w-32" />
              <BadgeSkeleton className="w-12" />
            </div>
            <Skeleton className="h-4 w-full" />
            <Skeleton className="h-4 w-2/3 sm:hidden" />
            <Skeleton className="hidden h-4 w-1/2 max-[430px]:block" />
          </div>
          <ButtonSkeleton size="sm" className="w-12" />
        </div>
      ))}
    </div>
  )
}

export default function SecurityPage() {
  const qc = useQueryClient()
  const { data, isLoading, refetch } = useTotp()
  const showSkeleton = useLoadingSkeleton(isLoading, 300, 200)
  const trusted = useQuery({
    queryKey: ['trusted-devices'],
    queryFn: () => api.get<TrustedDevice[]>('/api/trusted-devices'),
  })
  const trustedSkeleton = useLoadingSkeleton(trusted.isLoading)
  const [revokeTrusted, setRevokeTrusted] = React.useState<TrustedDevice | null>(null)
  const [setup, setSetup] = React.useState<TOTPSetup | null>(null)
  const [codes, setCodes] = React.useState<string[] | null>(null)
  const [saved, setSaved] = React.useState(false)
  const [code, setCode] = React.useState('')
  const [action, setAction] = React.useState<CodeAction>(null)
  const [busy, setBusy] = React.useState(false)
  const [error, setError] = React.useState('')

  const enabled = !!data?.enabled
  const left = data?.recoveryLeft ?? 0
  const total = data?.recoveryTotal ?? 10

  async function refresh() {
    await qc.invalidateQueries({ queryKey: ['totp'] })
    await qc.invalidateQueries({ queryKey: ['session'] })
  }

  async function startSetup() {
    setError('')
    setBusy(true)
    try {
      const res = await api.post<TOTPSetup>('/api/totp/setup', {})
      setSetup(res)
      setCodes(null)
      setSaved(false)
      setCode('')
    } catch (err) {
      setError(err instanceof Error ? err.message : '无法开始绑定，请重试')
    } finally {
      setBusy(false)
    }
  }

  async function confirmSetup() {
    if (!setup) return
    setError('')
    setBusy(true)
    try {
      const res = await api.post<{ recoveryCodes: string[] }>('/api/totp/enable', { code: code.trim() })
      setCodes(res.recoveryCodes)
      setSetup(null)
      setSaved(false)
      toast.success('两步验证已开启')
      await refresh()
    } catch (err) {
      setError(err instanceof Error ? err.message : '验证码不正确')
    } finally {
      setBusy(false)
    }
  }

  async function runAction() {
    if (!action) return
    setError('')
    setBusy(true)
    try {
      if (action === 'disable') {
        await api.post('/api/totp/disable', { code: code.trim() })
        toast.success('两步验证已关闭')
      } else {
        const res = await api.post<{ recoveryCodes: string[] }>('/api/totp/regenerate-recovery-codes', {
          code: code.trim(),
        })
        setCodes(res.recoveryCodes)
        setSaved(false)
        toast.success('恢复码已重新生成')
      }
      setAction(null)
      setCode('')
      await refresh()
    } catch (err) {
      setError(err instanceof Error ? err.message : action === 'disable' ? '关闭两步验证失败，请重试' : '重新生成恢复码失败，请重试')
    } finally {
      setBusy(false)
    }
  }

  function download() {
    if (!codes) return
    const body = [
      'Auth 两步验证恢复码',
      `生成时间：${new Date().toLocaleString('zh-CN')}`,
      '',
      ...codes,
      '',
      '每枚只能使用一次；用完后可在安全页重新生成。',
    ].join('\n')
    const url = URL.createObjectURL(new Blob([body], { type: 'text/plain;charset=utf-8' }))
    const a = document.createElement('a')
    a.href = url
    a.download = 'auth-recovery-codes.txt'
    a.click()
    URL.revokeObjectURL(url)
  }

  if (showSkeleton) {
    return (
      <div className="space-y-6" aria-busy="true">
        <Skeleton className="h-8 w-28" />
        <StatusCardSkeleton />
        <Card>
          <CardHeader>
            <Skeleton className="h-4 w-20" />
            <div>
              <Skeleton className="h-5 w-full" />
              <Skeleton className="h-5 w-2/3 sm:hidden" />
            </div>
          </CardHeader>
          <CardContent className="p-0">
            <TrustedDevicesSkeleton rows={1} />
          </CardContent>
        </Card>
      </div>
    )
  }
  if (!data && !codes) {
    if (isLoading) return null
    return <LoadError subject="两步验证状态" retry={refetch} />
  }

  return (
    <div className="space-y-6">
      <PageHeader title="两步验证" />

      {error && (
        <Alert variant="destructive">
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}

      {codes ? (
        <Card>
          <CardHeader>
            <CardTitle className="flex items-center gap-2">
              恢复码 <Badge variant="warning">只显示这一次</Badge>
            </CardTitle>
            <CardDescription>每枚只能使用一次，关闭页面后无法再次查看。</CardDescription>
          </CardHeader>
          <CardContent className="space-y-4">
            <div className="bg-muted grid grid-cols-2 gap-2 rounded-lg p-4 font-mono text-sm">
              {codes.map((c) => (
                <span key={c}>{c}</span>
              ))}
            </div>
            <div className="flex flex-wrap gap-2">
              <Button variant="outline" onClick={download}>
                <Download /> 下载恢复码
              </Button>
              <Button variant="outline" onClick={() => window.print()}>
                <Printer /> 打印
              </Button>
              <Button variant="outline" onClick={() => void navigator.clipboard.writeText(codes.join('\n')).then(() => toast.success('已复制'))}>
                复制全部
              </Button>
            </div>
            <label className="flex items-start gap-2 text-sm">
              <Checkbox checked={saved} onCheckedChange={(v) => setSaved(v === true)} className="mt-1" />
              <span>我已保存恢复码，之后无法再次查看</span>
            </label>
            <Button disabled={!saved} onClick={() => { setCodes(null); setSaved(false) }}>
              完成
            </Button>
          </CardContent>
        </Card>
      ) : setup ? (
        <Card>
          <CardHeader>
            <CardTitle>绑定验证器</CardTitle>
            <CardDescription>扫描二维码，或手动输入密钥。</CardDescription>
          </CardHeader>
          <CardContent className="space-y-4">
            <div className="flex flex-col gap-4 sm:flex-row sm:items-start">
              <img src={setup.qrPng} alt="两步验证二维码" className="size-40 rounded-lg border bg-white p-2" />
              <div className="min-w-0 flex-1 space-y-2">
                <p className="text-sm font-medium">手动输入密钥</p>
                <div className="flex items-center gap-1">
                  <code className="bg-muted min-w-0 flex-1 truncate rounded-md px-2 py-2 font-mono text-xs">{setup.secret}</code>
                  <CopyButton value={setup.secret} />
                </div>
                <CopyButton value={setup.otpauthUri} label="复制 otpauth 链接" size="sm" />
              </div>
            </div>
            <Separator />
            <div className="space-y-2">
              <Label htmlFor="setup-code">6 位验证码</Label>
              <OtpInput id="setup-code" value={code} onChange={setCode} maxLength={6} className="max-w-56" />
            </div>
            <div className="flex gap-2">
              <Button onClick={confirmSetup} disabled={busy || code.length !== 6}>
                {busy && <Loader2 className="motion-safe:animate-spin" />} 验证并开启
              </Button>
              <Button variant="outline" onClick={() => setSetup(null)} disabled={busy}>
                取消
              </Button>
            </div>
          </CardContent>
        </Card>
      ) : enabled ? (
        <Card>
          <CardHeader>
            <CardTitle>已开启</CardTitle>
            <CardDescription>
              开启于 {dateTime(data?.createdAt)}（{relativeTime(data?.createdAt)}）。
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-4">
            <div className="space-y-2">
              <div className="flex items-center justify-between text-sm">
                <span>恢复码剩余</span>
                <span className="text-muted-foreground tabular-nums">
                  {left} / {total}
                </span>
              </div>
              <Progress value={total ? (left / total) * 100 : 0} aria-label="恢复码剩余" />
              {left === 0 && (
                <p className="flex items-center gap-2 text-xs text-warning">
                  <TriangleAlert className="size-3.5" /> 恢复码已用尽，请重新生成。
                </p>
              )}
            </div>
            <div className="flex flex-wrap gap-2">
              <Button variant="outline" onClick={() => { setAction('regenerate'); setCode(''); setError('') }}>
                <RefreshCw /> 重新生成恢复码
              </Button>
              <Button variant="outline" className="text-destructive" onClick={() => { setAction('disable'); setCode(''); setError('') }}>
                <ShieldOff /> 关闭两步验证
              </Button>
            </div>
          </CardContent>
        </Card>
      ) : (
        <Card>
          <CardHeader>
            <CardTitle className="flex items-center gap-2">
              未开启 <Badge variant="warning">建议开启</Badge>
            </CardTitle>
            <CardDescription>登录时除密码外还需验证器动态码。</CardDescription>
          </CardHeader>
          <CardContent className="space-y-4">
            <p className="text-muted-foreground text-sm">
              开启时发放 10 枚一次性恢复码；关闭或重新生成需验证动态码或恢复码。
            </p>
            <Button onClick={startSetup} disabled={busy}>
              {busy ? <Loader2 className="motion-safe:animate-spin" /> : <ShieldCheck />} 开始绑定
            </Button>
          </CardContent>
        </Card>
      )}

      <Card>
        <CardHeader>
          <CardTitle>可信设备</CardTitle>
          <CardDescription>
            这些设备登录时跳过两步验证，30 天后或清除 cookie 后失效。
          </CardDescription>
        </CardHeader>
        <CardContent className="p-0">
          {trustedSkeleton ? (
            <TrustedDevicesSkeleton rows={1} />
          ) : trusted.isError ? (
            <LoadError subject="可信设备" retry={trusted.refetch} />
          ) : (trusted.data ?? []).length === 0 ? (
            <p className="text-muted-foreground p-6 text-sm">还没有可信设备。登录时可勾选信任 30 天。</p>
          ) : (
            <ul className="divide-y">
              {(trusted.data ?? []).map((d) => (
                <li key={d.id} className="flex flex-wrap items-center gap-3 px-4 py-4 sm:px-6">
                  <div className="bg-muted flex size-9 items-center justify-center rounded-md">
                    <ShieldCheck className="size-4" />
                  </div>
                  <div className="min-w-0 flex-1">
                    <p className="flex flex-wrap items-center gap-2 text-sm font-medium [overflow-wrap:anywhere]">
                      {d.label || '未知设备'}
                      {d.current && <Badge variant="secondary">本机</Badge>}
                    </p>
                    <p className="text-muted-foreground text-xs [overflow-wrap:anywhere]">
                      添加于 {dateTime(d.createdAt)} · 最近使用 {relativeTime(d.lastUsedAt)} · 有效至 {dateTime(d.expiresAt)}
                    </p>
                  </div>
                  <Button variant="ghost" size="sm" className="text-destructive" onClick={() => setRevokeTrusted(d)}>
                    撤销
                  </Button>
                </li>
              ))}
            </ul>
          )}
        </CardContent>
      </Card>

      <ConfirmDialog
        open={!!revokeTrusted}
        onOpenChange={(v) => !v && setRevokeTrusted(null)}
        title="撤销这台可信设备？"
        description="撤销后，这台设备下次登录会重新要求两步验证。"
        confirmLabel="撤销"
        destructive
        busy={busy}
        onConfirm={async () => {
          if (!revokeTrusted) return
          setBusy(true)
          try {
            await api.del(`/api/trusted-devices/${revokeTrusted.id}`)
            toast.success('已撤销')
            setRevokeTrusted(null)
            await trusted.refetch()
          } catch (err) {
            toast.error(err instanceof Error ? err.message : '撤销失败，请重试')
          } finally {
            setBusy(false)
          }
        }}
      />

      <Dialog open={!!action} onOpenChange={(v) => !v && setAction(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{action === 'disable' ? '关闭两步验证？' : '重新生成恢复码？'}</DialogTitle>
            <DialogDescription>
              {action === 'disable'
                ? '关闭后登录不再要求动态验证码，恢复码同时失效。需要验证当前动态码或一枚恢复码。'
                : '旧恢复码立即作废，新恢复码只显示一次。'}
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-2">
            <Label htmlFor="action-code">验证器码或恢复码</Label>
            <Input
              id="action-code"
              autoFocus
              value={code}
              onChange={(e) => setCode(e.target.value)}
            />
          </div>
          <DialogFooter>
            <Button variant="outline" onClick={() => setAction(null)} disabled={busy}>
              取消
            </Button>
            <Button
              variant={action === 'disable' ? 'destructive' : 'default'}
              onClick={runAction}
              disabled={busy || !code.trim()}
            >
              {busy && <Loader2 className="motion-safe:animate-spin" />} {action === 'disable' ? '关闭两步验证' : '重新生成恢复码'}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  )
}
