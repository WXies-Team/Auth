import * as React from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { toast } from 'sonner'
import { LogOut, MonitorSmartphone, RefreshCw } from 'lucide-react'
import { api } from '@/lib/api'
import { useSessions } from '@/lib/queries'
import type { SessionInfo } from '@/lib/types'
import { appLabel, dateTime, relativeTime } from '@/lib/format'
import { PageHeader } from '@/components/ui/page-header'
import { Card, CardContent } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Badge } from '@/components/ui/badge'
import { BadgeSkeleton, ButtonSkeleton, Skeleton } from '@/components/ui/skeleton'
import { LoadError } from '@/components/ui/load-error'
import { useLoadingSkeleton } from '@/lib/use-loading'
import { EmptyState } from '@/components/ui/empty-state'
import { ConfirmDialog } from '@/components/ui/confirm-dialog'

function SessionsSkeleton({ rows = 3 }: { rows?: number }) {
  return (
    <div aria-hidden="true" className="divide-y">
      {Array.from({ length: rows }).map((_, i) => {
        const current = i === 0
        return (
          <div key={i} className="flex flex-wrap items-start gap-3 px-4 py-4 sm:px-6">
            <Skeleton className="size-9 shrink-0 rounded-md" />
            <div className="min-w-0 flex-1 space-y-1">
              <div className="flex flex-wrap items-center gap-2">
                <Skeleton className={i % 2 === 0 ? 'h-5 w-36' : 'h-5 w-44'} />
                {current && <BadgeSkeleton className="w-12" />}
              </div>
              <div>
                <Skeleton className="h-4 w-3/4" />
                {i === 1 && <Skeleton className="h-4 w-1/2 sm:hidden" />}
              </div>
              <div>
                <Skeleton className="h-4 w-1/2" />
                <Skeleton className="h-4 w-1/3 sm:hidden" />
              </div>
            </div>
            {!current && <ButtonSkeleton size="sm" className="w-12" />}
          </div>
        )
      })}
    </div>
  )
}

export default function SessionsPage() {
  const qc = useQueryClient()
  const { data, isLoading, isFetching, refetch } = useSessions()
  const showSkeleton = useLoadingSkeleton(isLoading, 300, 200)
  const [target, setTarget] = React.useState<SessionInfo | null>(null)
  const [revokeOthers, setRevokeOthers] = React.useState(false)
  const [busy, setBusy] = React.useState(false)

  const rows = data?.sessions ?? []
  const others = rows.filter((r) => !r.current)

  async function kick() {
    if (!target) return
    setBusy(true)
    try {
      await api.del(`/api/sessions/${target.id}`)
      toast.success('已退出')
      setTarget(null)
      await qc.invalidateQueries({ queryKey: ['sessions'] })
    } catch (err) {
      toast.error(err instanceof Error ? err.message : '退出失败，请重试')
    } finally {
      setBusy(false)
    }
  }

  async function kickOthers() {
    setBusy(true)
    try {
      await api.post('/api/sessions/revoke-others', {})
      toast.success('已退出其他设备')
      setRevokeOthers(false)
      await qc.invalidateQueries({ queryKey: ['sessions'] })
    } catch (err) {
      toast.error(err instanceof Error ? err.message : '退出失败，请重试')
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="space-y-6">
      <PageHeader
        title="登录会话"
        actions={
          <>
            <Button variant="outline" size="sm" onClick={() => void refetch()} disabled={isFetching}>
              <RefreshCw className={isFetching ? 'motion-safe:animate-spin' : ''} /> 刷新
            </Button>
            {others.length > 0 && (
              <Button variant="outline" size="sm" onClick={() => setRevokeOthers(true)}>
                <LogOut /> 退出其他设备
              </Button>
            )}
          </>
        }
      />

      <Card>
        <CardContent className="p-0">
          {showSkeleton ? (
            <SessionsSkeleton rows={3} />
          ) : !data ? (
            isLoading ? null : <LoadError subject="登录设备" retry={refetch} />
          ) : rows.length === 0 ? (
            <EmptyState icon={MonitorSmartphone} title="只有当前这台设备有登录会话" />
          ) : (
            <ul className="divide-y">
              {rows.map((row) => (
                <li key={row.id} className="flex flex-wrap items-start gap-3 px-4 py-4 sm:px-6">
                  <div className="bg-muted flex size-9 shrink-0 items-center justify-center rounded-md">
                    <MonitorSmartphone className="size-4" />
                  </div>
                  <div className="min-w-0 flex-1 space-y-1">
                    <p className="flex flex-wrap items-center gap-2 text-sm font-medium [overflow-wrap:anywhere]">
                      {row.device || '未知设备'}
                      {row.current && <Badge variant="secondary">本机</Badge>}
                    </p>
                    <p className="text-muted-foreground text-xs [overflow-wrap:anywhere]">
                      {appLabel(row.app)} · {relativeTime(row.lastSeenAt)}
                      {row.ipRegion ? ` · ${row.ipRegion}` : ''} · {row.ip}
                    </p>
                    <p className="text-muted-foreground text-xs [overflow-wrap:anywhere]">
                      首次登录 {dateTime(row.createdAt)}
                      {row.expiresAt ? ` · 最晚 ${dateTime(row.expiresAt)}` : ''}
                    </p>
                  </div>
                  {!row.current && (
                    <Button variant="ghost" size="sm" className="text-destructive" onClick={() => setTarget(row)}>
                      退出
                    </Button>
                  )}
                </li>
              ))}
            </ul>
          )}
        </CardContent>
      </Card>

      <ConfirmDialog
        open={!!target}
        onOpenChange={(v) => !v && setTarget(null)}
        title="退出这台设备？"
        description={
          <>
            <span className="font-medium">{target?.device || '未知设备'}</span> 将立即失去访问权限，需要重新登录。
          </>
        }
        confirmLabel="退出这台设备"
        destructive
        busy={busy}
        onConfirm={kick}
      />
      <ConfirmDialog
        open={revokeOthers}
        onOpenChange={setRevokeOthers}
        title={`退出其他 ${others.length} 台设备？`}
        description="这些设备会立即失去访问权限，本机保持登录。"
        confirmLabel="退出其他设备"
        destructive
        busy={busy}
        onConfirm={kickOthers}
      />
    </div>
  )
}
