import * as React from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { toast } from 'sonner'
import { Activity, ChartColumn, Loader2, Settings2, TrendingDown, TrendingUp, Users } from 'lucide-react'
import { Area, AreaChart, ResponsiveContainer, Tooltip as ReTooltip, XAxis } from 'recharts'
import { api } from '@/lib/api'
import type { AIUsage } from '@/lib/types'
import { PageHeader } from '@/components/ui/page-header'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Select } from '@/components/ui/select'
import { Badge } from '@/components/ui/badge'
import { Progress } from '@/components/ui/progress'
import { BadgeSkeleton, Skeleton } from '@/components/ui/skeleton'
import { LoadError } from '@/components/ui/load-error'
import { useLoadingSkeleton } from '@/lib/use-loading'
import { StatCard } from '@/components/ui/stat-card'
import { EmptyState } from '@/components/ui/empty-state'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'

function AiStatSkeleton() {
  return (
    <Card aria-hidden="true">
      <div className="flex items-start justify-between gap-3 px-4 py-4 sm:px-6">
        <div className="min-w-0 flex-1 space-y-1">
          <Skeleton className="h-4 w-16" />
          <Skeleton className="h-8 w-12" />
          <Skeleton className="h-4 w-24" />
        </div>
        <Skeleton className="hidden size-8 shrink-0 rounded-md sm:block" />
      </div>
    </Card>
  )
}

function AiUsersSkeleton({ rows = 4 }: { rows?: number }) {
  return (
    <>
      <div aria-hidden="true" className="hidden lg:block">
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead><Skeleton className="h-4 w-12" /></TableHead>
              <TableHead><Skeleton className="h-4 w-10" /></TableHead>
              <TableHead><Skeleton className="h-4 w-10" /></TableHead>
              <TableHead className="w-48"><Skeleton className="h-4 w-16" /></TableHead>
              <TableHead><Skeleton className="h-4 w-10" /></TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {Array.from({ length: rows }).map((_, i) => (
              <TableRow key={i}>
                <TableCell>
                  <Skeleton className={i % 2 === 0 ? 'h-5 w-44 max-w-full' : 'h-5 w-36 max-w-full'} />
                  <Skeleton className="h-4 w-24" />
                </TableCell>
                <TableCell><Skeleton className="h-5 w-8" /></TableCell>
                <TableCell><Skeleton className="h-5 w-8" /></TableCell>
                <TableCell>
                  <div className="space-y-1">
                    <Skeleton className="h-2 w-full rounded-full" />
                    <Skeleton className="h-4 w-16" />
                  </div>
                </TableCell>
                <TableCell><Skeleton className="h-4 w-12" /></TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </div>
      <ul aria-hidden="true" className="divide-y lg:hidden">
        {Array.from({ length: rows }).map((_, i) => (
          <li key={i} className="px-4 py-3">
            <Skeleton className={i % 2 === 0 ? 'h-5 w-3/4 max-w-full' : 'h-5 w-2/3 max-w-full'} />
            <Skeleton className="mt-1 h-4 w-full" />
            <div className="mt-2 space-y-1">
              <Skeleton className="h-2 w-full rounded-full" />
              <Skeleton className="h-4 w-16" />
            </div>
          </li>
        ))}
      </ul>
    </>
  )
}

export default function AdminAIPage() {
  const qc = useQueryClient()
  const [days, setDays] = React.useState('30')
  const [quotaOpen, setQuotaOpen] = React.useState(false)
  const { data, isLoading, isError, refetch } = useQuery({
    queryKey: ['ai-usage', days],
    queryFn: () => api.get<AIUsage>(`/admin/ai-usage?days=${days}`),
  })

  const showSkeleton = useLoadingSkeleton(isLoading)
  const delta = data ? data.today - data.yesterday : 0
  const chart = (data?.days ?? []).map((d) => ({ ...d, label: d.date.slice(5) }))

  return (
    <div className="space-y-6">
      <PageHeader
        title="AI 用量"
        actions={
          <>
            <Select aria-label="时间范围" className="w-32" value={days} onChange={(e) => setDays(e.target.value)}>
              <option value="7">近 7 天</option>
              <option value="30">近 30 天</option>
              <option value="90">近 90 天</option>
            </Select>
            <Button variant="outline" onClick={() => setQuotaOpen(true)}>
              <Settings2 /> 编辑限额
            </Button>
          </>
        }
      />

      {showSkeleton ? (
        <div aria-busy="true" className="space-y-6">
          <div className="grid grid-cols-2 gap-3 sm:gap-4 lg:grid-cols-4">
            {[0, 1, 2, 3].map((i) => (
              <AiStatSkeleton key={i} />
            ))}
          </div>
          <Card aria-hidden="true">
            <CardHeader>
              <div className="flex items-center gap-2">
                <Skeleton className="h-4 w-24" />
                {/* 趋势徽标里的 TrendingUp 未限尺寸（lucide 默认 24px），徽标实际高 34px。 */}
                <BadgeSkeleton className="h-[34px] w-[72px]" />
              </div>
            </CardHeader>
            <CardContent>
              <Skeleton className="h-56 w-full" />
            </CardContent>
          </Card>
          <Card aria-hidden="true">
            <CardHeader>
              <Skeleton className="h-4 w-24" />
            </CardHeader>
            <CardContent className="p-0">
              <AiUsersSkeleton rows={4} />
            </CardContent>
          </Card>
        </div>
      ) : isError ? (
        <Card>
          <CardContent className="p-0">
            <LoadError subject="AI 用量" retry={refetch} />
          </CardContent>
        </Card>
      ) : (
        <>
          <div className="grid grid-cols-2 gap-3 sm:gap-4 lg:grid-cols-4">
            <StatCard label="今日调用" value={data?.today ?? 0} hint={delta === 0 ? '与昨日持平' : `较昨日 ${delta > 0 ? '+' : ''}${delta}`} icon={ChartColumn} />
            <StatCard
              label="全站剩余"
              value={data?.global ? Math.max(0, data.global.limit - data.global.used) : '—'}
              hint={data?.global ? `已用 ${data.global.used} / ${data.global.limit}` : '仅平台管理员可见'}
              icon={Activity}
            />
            <StatCard label="今日活跃" value={data?.activeToday ?? 0} hint="今日有调用的用户数" icon={Users} />
            <StatCard label="默认限额档" value={data?.defaultsUsed ?? 0} hint="0 表示四档都已单独配置" icon={Settings2} />
          </div>

          <Card>
            <CardHeader>
              <CardTitle className="flex items-center gap-2">
                调用趋势
                {delta >= 0 ? <Badge variant="warning"><TrendingUp /> 上升</Badge> : <Badge variant="success"><TrendingDown /> 下降</Badge>}
              </CardTitle>
            </CardHeader>
            <CardContent>
              <div className="h-56 w-full">
                <ResponsiveContainer width="100%" height="100%">
                  <AreaChart data={chart} margin={{ left: 0, right: 8, top: 8, bottom: 0 }}>
                    <defs>
                      <linearGradient id="aiFill" x1="0" y1="0" x2="0" y2="1">
                        <stop offset="0%" stopColor="var(--chart-1)" stopOpacity={0.35} />
                        <stop offset="100%" stopColor="var(--chart-1)" stopOpacity={0.02} />
                      </linearGradient>
                    </defs>
                    <XAxis dataKey="label" tickLine={false} axisLine={false} fontSize={12} stroke="var(--muted-foreground)" />
                    <ReTooltip
                      contentStyle={{ background: 'var(--popover)', border: '1px solid var(--border)', borderRadius: 8, fontSize: 12 }}
                      labelStyle={{ color: 'var(--muted-foreground)' }}
                    />
                    <Area type="monotone" dataKey="count" name="调用" stroke="var(--chart-1)" fill="url(#aiFill)" strokeWidth={2} />
                  </AreaChart>
                </ResponsiveContainer>
              </div>
            </CardContent>
          </Card>

          <Card>
            <CardHeader>
              <CardTitle>用户明细</CardTitle>
            </CardHeader>
            <CardContent className="p-0">
              {(data?.users ?? []).length === 0 ? (
                <EmptyState
                  icon={Activity}
                  title="所选区间内还没有调用"
                  action={
                    days !== '90' ? (
                      <Button variant="outline" size="sm" onClick={() => setDays('90')}>
                        查看近 90 天
                      </Button>
                    ) : undefined
                  }
                  className="py-8"
                />
              ) : (
                <>
                  <div className="hidden lg:block">
                    <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead>用户</TableHead>
                      <TableHead>今日</TableHead>
                      <TableHead>区间</TableHead>
                      <TableHead className="w-48">今日限额</TableHead>
                      <TableHead>占比</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {data!.users.map((u) => (
                      <TableRow key={u.uid}>
                        <TableCell>
                          <p className="text-sm font-medium">{u.email}</p>
                          <p className="text-muted-foreground text-xs">uid {u.uid}</p>
                        </TableCell>
                        <TableCell className="tabular-nums">{u.today}</TableCell>
                        <TableCell className="tabular-nums">{u.range}</TableCell>
                        <TableCell>
                          <div className="space-y-1">
                            <Progress value={u.limitToday ? Math.min(100, (u.today / u.limitToday) * 100) : 0} aria-label={`${u.email} 今日限额`} />
                            <p className="text-muted-foreground text-xs">{u.today} / {u.limitToday}</p>
                          </div>
                        </TableCell>
                        <TableCell className="text-muted-foreground text-xs">{(u.share * 100).toFixed(1)}%</TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                    </Table>
                  </div>

                  <ul className="divide-y lg:hidden">
                    {data!.users.map((u) => (
                      <li key={u.uid} className="px-4 py-3">
                        <p className="text-sm font-medium [overflow-wrap:anywhere]">{u.email}</p>
                        <p className="text-muted-foreground mt-1 text-xs">
                          uid {u.uid} · 今日 {u.today} 次 · 区间 {u.range} 次 · 占比 {(u.share * 100).toFixed(1)}%
                        </p>
                        <div className="mt-2 space-y-1">
                          <Progress
                            value={u.limitToday ? Math.min(100, (u.today / u.limitToday) * 100) : 0}
                            aria-label={`${u.email} 今日限额`}
                          />
                          <p className="text-muted-foreground text-xs">{u.today} / {u.limitToday}</p>
                        </div>
                      </li>
                    ))}
                  </ul>
                </>
              )}
            </CardContent>
          </Card>
        </>
      )}

      <QuotaDialog open={quotaOpen} onOpenChange={setQuotaOpen} onDone={() => void qc.invalidateQueries({ queryKey: ['ai-usage'] })} />
    </div>
  )
}

function QuotaDialog({ open, onOpenChange, onDone }: { open: boolean; onOpenChange: (v: boolean) => void; onDone: () => void }) {
  const [values, setValues] = React.useState({ rate: '', conc: '', concGlobal: '', user: '', global: '' })
  const [busy, setBusy] = React.useState(false)
  const keys = [
    ['rate', 'ai_rate_per_minute', '每分钟请求'],
    ['conc', 'ai_concurrency', '每用户并发'],
    ['concGlobal', 'ai_concurrency_global', '全站并发'],
    ['user', 'ai_daily_per_user', '每用户每日'],
    ['global', 'ai_daily_global', '全站每日'],
  ] as const

  async function save() {
    setBusy(true)
    const saved: string[] = []
    try {
      for (const [k, key, label] of keys) {
        const v = values[k].trim()
        if (!v) continue
        await api.put(`/admin/config/${key}`, { value: v })
        saved.push(label)
      }
      toast.success(saved.length ? `已保存：${saved.join('、')}` : '没有修改')
      onOpenChange(false)
      onDone()
    } catch (err) {
      toast.error(`${saved.length ? `已保存 ${saved.length} 项；` : ''}${err instanceof Error ? err.message : '保存失败，请重试'}`)
    } finally {
      setBusy(false)
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>编辑 AI 限额</DialogTitle>
          <DialogDescription>正整数；留空不修改，保存后约 10 秒生效。</DialogDescription>
        </DialogHeader>
        <div className="grid grid-cols-1 items-start gap-4 sm:grid-cols-2">
          {keys.map(([k, , label]) => (
            <div key={k} className="space-y-2">
              <Label>{label}</Label>
              <Input
                inputMode="numeric"
                value={values[k]}
                onChange={(e) => setValues((prev) => ({ ...prev, [k]: e.target.value.replace(/\D/g, '') }))}

              />
            </div>
          ))}
        </div>
        <DialogFooter>
          <Button variant="outline" onClick={() => onOpenChange(false)} disabled={busy}>取消</Button>
          <Button onClick={save} disabled={busy}>
            {busy && <Loader2 className="motion-safe:animate-spin" />} 保存
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
