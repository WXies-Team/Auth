import * as React from 'react'
import { Link } from 'react-router-dom'
import { Select } from '@/components/ui/select'
import { Activity, CircleCheck, CircleX, RefreshCw } from 'lucide-react'
import { actionLabel, PAGE, useSecurityLog } from '@/lib/security-log'
import { appLabel, dateTime, relativeTime } from '@/lib/format'
import { PageHeader } from '@/components/ui/page-header'
import { Card, CardContent } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { BadgeSkeleton, Skeleton } from '@/components/ui/skeleton'
import { LoadError } from '@/components/ui/load-error'
import { useLoadingSkeleton } from '@/lib/use-loading'
import { EmptyState } from '@/components/ui/empty-state'
import { Pagination } from '@/components/ui/pagination'
import { Button } from '@/components/ui/button'

function ActivitySkeleton({ rows = 4 }: { rows?: number }) {
  return (
    <div aria-hidden="true" className="divide-y">
      {Array.from({ length: rows }).map((_, i) => (
        <div key={i} className="flex flex-wrap items-start gap-3 px-4 py-4 sm:px-6">
          <Skeleton className="mt-1 size-8 shrink-0 rounded-full" />
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-2">
              <Skeleton className={i % 2 === 0 ? 'h-5 w-28' : 'h-5 w-36'} />
              {i % 3 === 0 && <BadgeSkeleton className="w-16" />}
              <BadgeSkeleton className={i % 2 === 0 ? 'w-12' : 'w-14'} />
            </div>
            <Skeleton className="h-4 w-2/3" />
            {i % 2 === 0 && (
              <div className="mt-2 py-1">
                <Skeleton className="h-4 w-20" />
              </div>
            )}
          </div>
        </div>
      ))}
    </div>
  )
}

export default function ActivityPage() {
  const [page, setPage] = React.useState(1)
  const [filter, setFilter] = React.useState('all')
  const { data, isLoading, isFetching, refetch, isError } = useSecurityLog(page)
  const all = data?.items ?? []
  const rows = all.filter((row) => filter === 'all' || (filter === 'login' ? row.action.startsWith('login.') : row.result === 'fail'))
  const showSkeleton = useLoadingSkeleton(isLoading, 300, 200)

  return (
    <div className="space-y-6">
      <PageHeader
        title="安全活动"
        actions={
          <>
            <Button variant="outline" size="sm" disabled={isFetching} onClick={() => void refetch()}>
              <RefreshCw className={isFetching ? 'motion-safe:animate-spin' : ''} />刷新
            </Button>
            <Button variant="outline" size="sm" asChild><Link to="/web/console/sessions">管理登录会话</Link></Button>
            <Button variant="outline" size="sm" asChild><Link to="/web/console/account">修改密码</Link></Button>
          </>
        }
      />

      <div className="flex flex-wrap items-center justify-between gap-3">
        <Select aria-label="筛选本页活动" className="w-auto" value={filter} onChange={(e) => setFilter(e.target.value)}>
          <option value="all">本页全部活动</option>
          <option value="login">本页登录记录</option>
          <option value="fail">本页失败记录</option>
        </Select>
        <span role="status" className="text-muted-foreground text-xs">
          {data && !isError && `本页显示 ${rows.length} / ${all.length} 条 · 失败 ${all.filter((row) => row.result === 'fail').length} 条`}
        </span>
      </div>
      <Card>
        <CardContent className="p-0">
          {showSkeleton ? (
            <ActivitySkeleton rows={4} />
          ) : isError || !data ? (
            isError ? <LoadError subject="安全活动" retry={refetch} /> : isLoading ? null : <LoadError subject="安全活动" retry={refetch} />
          ) : !rows.length && all.length ? (
            <EmptyState icon={Activity} title="本页没有匹配的活动" action={<Button variant="outline" onClick={() => setFilter('all')}>清除筛选</Button>} />
          ) : rows.length === 0 ? (
            <EmptyState icon={Activity} title="还没有安全活动" />
          ) : (
            <ul className="divide-y">
              {rows.map((row) => (
                <li key={row.id} className="flex flex-wrap items-start gap-3 px-4 py-4 sm:px-6">
                  <div
                    className={
                      'mt-1 flex size-8 shrink-0 items-center justify-center rounded-full ' +
                      (row.result === 'ok' ? 'bg-success/10 text-success' : 'bg-destructive/10 text-destructive')
                    }
                  >
                    {row.result === 'ok' ? <CircleCheck className="size-4" /> : <CircleX className="size-4" />}
                  </div>
                  <div className="min-w-0 flex-1">
                    <p className="flex flex-wrap items-center gap-2 text-sm font-medium">
                      {actionLabel(row.action)}
                      {row.detail?.app && <Badge variant="secondary">{appLabel(row.detail.app)}</Badge>}
                      {row.result === 'ok' ? (
                        <Badge variant="success">成功</Badge>
                      ) : (
                        <Badge variant="destructive">失败</Badge>
                      )}
                    </p>
                    <p className="text-muted-foreground text-xs [overflow-wrap:anywhere]">
                      {dateTime(row.ts)} · {relativeTime(row.ts)}
                      {row.ip ? ` · ${row.ip}` : ''}
                    </p>
                    {(row.userAgent || Object.keys(row.detail ?? {}).some((k) => k !== 'app')) && (
                      <details className="mt-2 text-xs [overflow-wrap:anywhere]">
                        <summary className="cursor-pointer py-1">活动详情</summary>
                        {row.userAgent && <p className="mt-1">客户端：{row.userAgent}</p>}
                        {Object.entries(row.detail ?? {}).filter(([k]) => k !== 'app').map(([key, value]) => (
                          <p key={key} className="mt-1">{key}：{String(value)}</p>
                        ))}
                      </details>
                    )}
                  </div>
                </li>
              ))}
            </ul>
          )}
        </CardContent>
      </Card>

      {data && data.total > PAGE && (
        <Pagination page={page} pageSize={PAGE} total={data.total} onPage={setPage} />
      )}
    </div>
  )
}
