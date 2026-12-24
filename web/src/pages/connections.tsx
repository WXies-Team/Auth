import { useQuery, useQueryClient } from '@tanstack/react-query'
import { toast } from 'sonner'
import { AppWindow, ShieldCheck } from 'lucide-react'
import { api } from '@/lib/api'
import type { ConnectedApp } from '@/lib/types'
import { appLabel, dateTime, relativeTime } from '@/lib/format'
import { PageHeader } from '@/components/ui/page-header'
import { Card, CardContent } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { ButtonSkeleton, Skeleton } from '@/components/ui/skeleton'
import { LoadError } from '@/components/ui/load-error'
import { useLoadingSkeleton } from '@/lib/use-loading'
import { EmptyState } from '@/components/ui/empty-state'
import { ConfirmDialog } from '@/components/ui/confirm-dialog'
import * as React from 'react'

function ConnectionsSkeleton({ rows = 2 }: { rows?: number }) {
  return (
    <div aria-hidden="true" className="divide-y">
      {Array.from({ length: rows }).map((_, i) => (
        <div key={i} className="flex flex-wrap items-center gap-3 px-4 py-4 sm:px-6">
          <Skeleton className="size-9 shrink-0 rounded-md" />
          <div className="min-w-0 flex-1">
            <Skeleton className={i % 2 === 0 ? 'h-5 w-32' : 'h-5 w-24'} />
            <div>
              <Skeleton className="h-4 w-3/4" />
              <Skeleton className="h-4 w-1/2 sm:hidden" />
            </div>
            <div className="mt-1 flex items-start gap-1">
              <Skeleton className="mt-0.5 size-3 shrink-0 rounded-sm" />
              <div className="min-w-0 flex-1">
                <Skeleton className={i % 2 === 0 ? 'h-4 w-full' : 'h-4 w-2/3'} />
                {i % 2 === 0 && (
                  <>
                    <Skeleton className="h-4 w-full sm:hidden" />
                    <Skeleton className="h-4 w-2/3 sm:hidden" />
                  </>
                )}
              </div>
            </div>
          </div>
          <ButtonSkeleton size="sm" className="w-[72px]" />
        </div>
      ))}
    </div>
  )
}

export default function ConnectionsPage() {
  const qc = useQueryClient()
  const { data, isLoading, error, refetch } = useQuery({
    queryKey: ['connected-apps'],
    queryFn: () => api.get<ConnectedApp[]>('/api/connected-apps'),
  })
  const [target, setTarget] = React.useState<ConnectedApp | null>(null)
  const [busy, setBusy] = React.useState(false)

  async function revoke() {
    if (!target) return
    setBusy(true)
    try {
      await api.del(`/api/connected-apps/${target.app}`)
      toast.success('已撤销授权')
      setTarget(null)
      await qc.invalidateQueries({ queryKey: ['connected-apps'] })
    } catch (err) {
      toast.error(err instanceof Error ? err.message : '撤销失败，请重试')
    } finally {
      setBusy(false)
    }
  }

  const rows = data ?? []
  const showSkeleton = useLoadingSkeleton(isLoading)

  return (
    <div className="space-y-6">
      <PageHeader
        title="已授权应用"
        description="撤销后，登录会话会在下次校验时失效。"
      />

      <Card>
        <CardContent className="p-0">
          {showSkeleton ? (
            <ConnectionsSkeleton rows={2} />
          ) : error ? (
            <LoadError subject="已授权应用" retry={refetch} />
          ) : rows.length === 0 ? (
            <EmptyState icon={AppWindow} title="还没有授权过应用" />
          ) : (
            <ul className="divide-y">
              {rows.map((row) => (
                <li key={row.app} className="flex flex-wrap items-center gap-3 px-4 py-4 sm:px-6">
                  <div className="bg-muted flex size-9 shrink-0 items-center justify-center rounded-md">
                    <AppWindow className="size-4" />
                  </div>
                  <div className="min-w-0 flex-1">
                    <p className="flex flex-wrap items-center gap-2 text-sm font-medium [overflow-wrap:anywhere]">
                      {row.name || appLabel(row.app)}
                    </p>
                    <p className="text-muted-foreground text-xs">
                      授权于 {dateTime(row.createdAt)} · 最近使用 {relativeTime(row.lastUsedAt)}
                    </p>
                    <p className="text-muted-foreground mt-1 flex items-start gap-1 text-xs">
                      <ShieldCheck className="mt-0.5 size-3 shrink-0" />
                      <span className="min-w-0 [overflow-wrap:anywhere]">
                        权限：{row.scopes?.length ? row.scopes.map((s) => ({
                          uid: '账号标识',
                          openid: '账号标识',
                          avatar: '查看头像',
                          nickname: '查看昵称',
                          'profile.write': '编辑昵称和头像',
                          offline_access: '未使用应用时保持登录并访问已授权资料',
                        } as Record<string, string>)[s] ?? s).filter((v, i, a) => a.indexOf(v) === i).join('、') : '账号标识'}
                      </span>
                    </p>
                  </div>
                  <Button variant="outline" size="sm" className="text-destructive" onClick={() => setTarget(row)}>
                    撤销授权
                  </Button>
                </li>
              ))}
            </ul>
          )}
        </CardContent>
      </Card>

      <ConfirmDialog
        open={!!target}
        onOpenChange={(v) => !v && setTarget(null)}
        title={`撤销 ${target ? target.name || appLabel(target.app) : ''} 的授权？`}
        description="该应用将无法再用当前账号登录，直到重新授权。"
        confirmLabel="撤销授权"
        destructive
        busy={busy}
        onConfirm={revoke}
      />
    </div>
  )
}
