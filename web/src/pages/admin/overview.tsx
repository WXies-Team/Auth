import { Link } from 'react-router-dom'
import { useQuery } from '@tanstack/react-query'
import { RefreshCw } from 'lucide-react'
import { api } from '@/lib/api'
import type { AdminProject, SessionPage } from '@/lib/types'
import { appLabel, dateTime } from '@/lib/format'
import { PageHeader } from '@/components/ui/page-header'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { StatCard } from '@/components/ui/stat-card'
import { Skeleton } from '@/components/ui/skeleton'
import { LoadError } from '@/components/ui/load-error'

function ProjectRowsSkeleton({ rows = 3 }: { rows?: number }) {
  return (
    <div aria-hidden="true" className="space-y-3">
      {Array.from({ length: rows }).map((_, i) => (
        <div key={i} className="flex flex-wrap items-center justify-between gap-2 rounded-md border p-3">
          <Skeleton className={i % 2 === 0 ? 'h-5 w-28' : 'h-5 w-24'} />
          <Skeleton className={i % 2 === 0 ? 'h-4 w-32' : 'h-4 w-28'} />
        </div>
      ))}
    </div>
  )
}

function ActiveSessionsSkeleton({ rows = 3 }: { rows?: number }) {
  return (
    <div aria-hidden="true" className="space-y-3">
      {Array.from({ length: rows }).map((_, i) => (
        <div key={i} className="space-y-1">
          <Skeleton className={i % 2 === 0 ? 'h-5 w-3/4' : 'h-5 w-2/3'} />
          <Skeleton className={i % 2 === 0 ? 'h-4 w-1/2' : 'h-4 w-3/5'} />
        </div>
      ))}
    </div>
  )
}

export default function AdminOverviewPage() {
  const sessions = useQuery({
    queryKey: ['admin-sessions', 'overview'],
    queryFn: () => api.get<SessionPage>('/admin/sessions?limit=5&offset=0'),
    staleTime: 0,
  })
  const projects = useQuery({
    queryKey: ['admin-projects'],
    queryFn: () => api.get<{ projects: AdminProject[] }>('/admin/projects'),
    staleTime: 0,
  })
  const busy = projects.isFetching || sessions.isFetching
  const list = projects.data?.projects
  return (
    <div className="space-y-6">
      <PageHeader title="管理概览"
        actions={<Button variant="outline" disabled={busy} onClick={() => {
          void projects.refetch()
          void sessions.refetch()
        }}><RefreshCw className={busy ? 'motion-safe:animate-spin' : ''} />刷新</Button>} />
      <div aria-busy={busy} className="grid grid-cols-2 gap-4 lg:grid-cols-4">
        <StatCard label="可管理项目" value={projects.isLoading ? <Skeleton className="h-8 w-12" /> : list?.length ?? '—'} />
        <StatCard label="仅限受邀" value={projects.isLoading ? <Skeleton className="h-8 w-12" /> : list?.filter((p) => p.restricted).length ?? '—'} />
        <StatCard label="活跃会话" value={sessions.isLoading ? <Skeleton className="h-8 w-12" /> : sessions.data?.total ?? '—'} />
        <StatCard label="会话用户" value={sessions.isLoading ? <Skeleton className="h-8 w-12" /> : sessions.data?.totalUsers ?? '—'} />
      </div>
      <div className="grid gap-4 lg:grid-cols-2">
        <Card>
          <CardHeader><CardTitle>项目访问</CardTitle></CardHeader>
          <CardContent className="space-y-3">
            {projects.isLoading ? <ProjectRowsSkeleton rows={4} /> : projects.isError ? <LoadError subject="项目" retry={projects.refetch} /> :
              list?.length ? list.map((p) => (
                <Link key={p.app} to={`/web/admin/access?app=${encodeURIComponent(p.app)}`}
                  className="hover:bg-muted flex flex-wrap items-center justify-between gap-2 rounded-md border p-3 text-sm">
                  <span className="min-w-0 [overflow-wrap:anywhere]">{p.name || appLabel(p.app)}</span>
                  <span className="text-muted-foreground text-xs [overflow-wrap:anywhere]">{p.restricted ? '仅限受邀' : '开放登录'} · {p.members.length} 名成员</span>
                </Link>
              )) : <p className="text-sm">暂无可管理项目</p>}
            <Button variant="outline" asChild><Link to="/web/admin/access">管理项目</Link></Button>
          </CardContent>
        </Card>
        <Card>
          <CardHeader><CardTitle>活跃会话</CardTitle></CardHeader>
          <CardContent className="space-y-3">
            {sessions.isLoading ? <ActiveSessionsSkeleton rows={3} /> : sessions.isError ? <LoadError subject="会话" retry={sessions.refetch} /> :
              sessions.data?.items?.length ? sessions.data.items.map((row) => (
                <div key={row.id} className="space-y-1 text-sm [overflow-wrap:anywhere]">
                  <p>{row.email} · {appLabel(row.app)}</p>
                  <p className="text-muted-foreground text-xs">{row.device || '未知设备'} · {dateTime(row.lastSeenAt)}</p>
                </div>
              )) : <p className="text-sm">暂无活跃会话</p>}
            <Button variant="outline" asChild><Link to="/web/admin/sessions">查看全部会话</Link></Button>
          </CardContent>
        </Card>
      </div>
    </div>
  )
}
