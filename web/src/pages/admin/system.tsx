import { useQuery } from '@tanstack/react-query'
import { CircleCheck, CircleX, Fingerprint, Monitor, ShieldCheck, Users } from 'lucide-react'
import { api } from '@/lib/api'
import type { SystemStatus } from '@/lib/types'
import { relativeTime } from '@/lib/format'
import { PageHeader } from '@/components/ui/page-header'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { BadgeSkeleton, Skeleton } from '@/components/ui/skeleton'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { StatCard } from '@/components/ui/stat-card'

function Status({ ok, label }: { ok: boolean; label: string }) {
  return (
    <div className="flex items-center justify-between gap-3 py-2">
      <span className="min-w-0 text-sm [overflow-wrap:anywhere]">{label}</span>
      {ok ? (
        <Badge variant="success"><CircleCheck className="size-3" /> 正常</Badge>
      ) : (
        <Badge variant="destructive"><CircleX className="size-3" /> 未就绪</Badge>
      )}
    </div>
  )
}

function StatCardSkeleton() {
  return (
    <Card aria-hidden="true">
      <div className="flex items-start justify-between gap-3 px-4 py-4 sm:px-6">
        <div className="min-w-0 flex-1 space-y-1">
          <Skeleton className="h-4 w-16" />
          <Skeleton className="h-8 w-12" />
        </div>
        <Skeleton className="hidden size-8 shrink-0 rounded-md sm:block" />
      </div>
    </Card>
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
      <PageHeader title="系统状态" />

      {error && (
        <Alert variant="destructive">
          <AlertDescription>{error.message}</AlertDescription>
        </Alert>
      )}

      {isLoading ? (
        <div className="space-y-6" aria-busy="true">
          <div className="grid grid-cols-2 gap-3 sm:gap-4 lg:grid-cols-4">
            {[0, 1, 2, 3].map((i) => (
              <StatCardSkeleton key={i} />
            ))}
          </div>
          <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
            <Card aria-hidden="true">
              <CardHeader>
                <Skeleton className="h-4 w-20" />
                <div>
                  <Skeleton className="h-5 w-full" />
                  <Skeleton className="h-5 w-2/3 sm:hidden" />
                </div>
              </CardHeader>
              <CardContent className="divide-y">
                {[0, 1, 2, 3].map((row) => (
                  <div key={row} className="flex items-center justify-between gap-3 py-2">
                    <Skeleton className={row % 2 === 0 ? 'h-5 w-32' : 'h-5 w-24'} />
                    <BadgeSkeleton className="w-16" />
                  </div>
                ))}
              </CardContent>
            </Card>
            <Card aria-hidden="true">
              <CardHeader>
                <Skeleton className="h-4 w-20" />
              </CardHeader>
              <CardContent className="space-y-3">
                <Skeleton className="h-4 w-3/4" />
              </CardContent>
            </Card>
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
                <CardTitle>运行信息</CardTitle>
              </CardHeader>
              <CardContent className="space-y-3 text-sm">
                {data.mailLastError && (
                  <p className="text-destructive break-all text-xs">最近发信错误：{data.mailLastError}</p>
                )}
                <p className="text-muted-foreground text-xs [overflow-wrap:anywhere]">
                  {data.runtime} · 数据库 {data.counts.tables} 张表 / {data.counts.indexes} 个索引 · schema {data.schemaVersion}
                </p>
              </CardContent>
            </Card>
          </div>
        </>
      ) : null}
    </div>
  )
}
