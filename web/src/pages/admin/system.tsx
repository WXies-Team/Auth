import { useQuery } from '@tanstack/react-query'
import { CircleCheck, CircleX, Database, Fingerprint, Mail, Monitor, ShieldCheck, Users } from 'lucide-react'
import { api } from '@/lib/api'
import type { SystemStatus } from '@/lib/types'
import { relativeTime } from '@/lib/format'
import { PageHeader } from '@/components/ui/page-header'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { Skeleton } from '@/components/ui/skeleton'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { StatCard } from '@/components/ui/stat-card'

function Status({ ok, label }: { ok: boolean; label: string }) {
  return (
    <div className="flex items-center justify-between gap-3 py-2">
      <span className="text-sm">{label}</span>
      {ok ? (
        <Badge variant="success"><CircleCheck className="size-3" /> 正常</Badge>
      ) : (
        <Badge variant="destructive"><CircleX className="size-3" /> 未就绪</Badge>
      )}
    </div>
  )
}

export default function AdminSystemPage() {
  const { data, isLoading, error } = useQuery({
    queryKey: ['admin-status'],
    queryFn: () => api.get<SystemStatus>('/admin/status'),
    refetchInterval: 30_000,
  })

  return (
    <div className="space-y-6">
      <PageHeader title="系统状态" description="每 30 秒刷新。" />

      {error && (
        <Alert variant="destructive">
          <AlertDescription>{error.message}</AlertDescription>
        </Alert>
      )}

      {isLoading ? (
        <div className="space-y-6" aria-busy="true">
          <div className="grid grid-cols-2 gap-3 sm:gap-4 lg:grid-cols-4">
            {[0, 1, 2, 3].map((i) => <Skeleton key={i} className="h-24" />)}
          </div>
          <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
            {[0, 1].map((i) => (
              <Card key={i}>
                <CardHeader>
                  <Skeleton className="h-5 w-28" />
                  <Skeleton className="h-3 w-2/3" />
                </CardHeader>
                <CardContent className="space-y-3">
                  {[0, 1, 2, 3].map((row) => (
                    <div key={row} className="flex items-center justify-between gap-3">
                      <Skeleton className="h-4 w-32" />
                      <Skeleton className="h-5 w-14 rounded-full" />
                    </div>
                  ))}
                </CardContent>
              </Card>
            ))}
          </div>
        </div>
      ) : data ? (
        <>
          <div className="grid grid-cols-2 gap-3 sm:gap-4 lg:grid-cols-4">
            <StatCard label="账号" value={data.counts.users} icon={Users} />
            <StatCard label="活跃会话" value={data.counts.sessions} icon={Monitor} />
            <StatCard label="Passkey" value={data.counts.passkeys} icon={Fingerprint} />
            <StatCard label="两步验证" value={data.counts.totp} icon={ShieldCheck} />
          </div>

          <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
            <Card>
              <CardHeader>
                <CardTitle>运行状态</CardTitle>
                <CardDescription>
                  {data.version}
                  {data.buildCommit ? ` · ${data.buildCommit.slice(0, 7)}` : ''} · 已运行{' '}
                  {Math.floor(data.uptimeSeconds / 3600)} 小时
                  {data.startedAt ? `（启动于 ${relativeTime(data.startedAt)}）` : ''}
                </CardDescription>
              </CardHeader>
              <CardContent className="divide-y">
                <Status ok={data.dbOK} label={`数据库 · ${data.dbLatencyMs} ms`} />
                <Status ok={data.mailConfigured} label="邮件发信" />
                <Status ok={data.jwtConfigured} label="JWT 密钥" />
                <Status ok={data.passkeysConfigured} label="Passkey / WebAuthn" />
              </CardContent>
            </Card>

            <Card>
              <CardHeader>
                <CardTitle>最近检查</CardTitle>
              </CardHeader>
              <CardContent className="space-y-3 text-sm">
                <div className="flex items-center gap-2">
                  <Database className="text-muted-foreground size-4" />
                  <span>数据库延迟 {data.dbLatencyMs} ms</span>
                </div>
                <div className="flex items-center gap-2">
                  <Mail className="text-muted-foreground size-4" />
                  <span>{data.mailConfigured ? 'SMTP 四键齐全' : 'SMTP 未配置，验证码邮件发不出去'}</span>
                </div>
                {data.mailLastError && (
                  <p className="text-destructive break-all text-xs">最近发信错误：{data.mailLastError}</p>
                )}
                <p className="text-muted-foreground text-xs">
                  {data.runtime} · 数据库 {data.counts.tables} 张表 / {data.counts.indexes} 个索引 · schema {data.schemaVersion}
                </p>
                <div className="flex items-center gap-2">
                  <Fingerprint className="text-muted-foreground size-4" />
                  <span>{data.passkeysConfigured ? 'WebAuthn RP 已就绪' : 'WebAuthn 未配置'}</span>
                </div>
              </CardContent>
            </Card>
          </div>
        </>
      ) : null}
    </div>
  )
}
