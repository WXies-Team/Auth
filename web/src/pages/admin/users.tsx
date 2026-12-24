import * as React from 'react'
import { keepPreviousData, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link, useSearchParams } from 'react-router-dom'
import { toast } from 'sonner'
import {
  Ban,
  SquareCheck,
  UserCheck,
  KeyRound,
  Loader2,
  MailPlus,
  MonitorSmartphone,
  Search,
  Users,
} from 'lucide-react'
import { api } from '@/lib/api'
import { APPS } from '@/lib/apps'
import type { AdminInvite, AdminUser, Page } from '@/lib/types'
import { dateOnly, roleLabel } from '@/lib/format'
import { PageHeader } from '@/components/ui/page-header'
import { Card, CardContent } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { SavedViews } from '@/components/ui/saved-views'
import { Badge } from '@/components/ui/badge'
import { Checkbox } from '@/components/ui/checkbox'
import { BadgeSkeleton, ButtonSkeleton, Skeleton } from '@/components/ui/skeleton'
import { LoadError } from '@/components/ui/load-error'
import { useLoadingSkeleton } from '@/lib/use-loading'
import { EmptyState } from '@/components/ui/empty-state'
import { Pagination } from '@/components/ui/pagination'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Label } from '@/components/ui/label'

const PAGE = 20

function inviteState(state: AdminInvite['state']): string {
  return state === 'pending' ? '待接受' : state === 'accepted' ? '已接受' : state === 'revoked' ? '已撤销' : '已过期'
}

function UsersSkeleton({ rows = 4 }: { rows?: number }) {
  // 与真实结果区同构：桌面表格与移动列表是同级的两个直系子节点，保留 space-y-3 的原始间距。
  return (
    <>
      <div aria-hidden="true" className="hidden lg:block">
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead className="w-10"><Skeleton className="size-4 rounded-[4px]" /></TableHead>
              <TableHead><Skeleton className="h-4 w-12" /></TableHead>
              <TableHead><Skeleton className="h-4 w-10" /></TableHead>
              <TableHead><Skeleton className="h-4 w-10" /></TableHead>
              <TableHead><Skeleton className="h-4 w-10" /></TableHead>
              <TableHead><Skeleton className="h-4 w-10" /></TableHead>
              <TableHead className="text-right">
                <div className="flex justify-end"><Skeleton className="h-4 w-10" /></div>
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {Array.from({ length: rows }).map((_, i) => (
              <TableRow key={i}>
                <TableCell><Skeleton className="size-4 rounded-[4px]" /></TableCell>
                <TableCell>
                  <div className="flex items-center gap-2">
                    <Skeleton className={i % 2 === 0 ? 'h-5 w-44 max-w-full' : 'h-5 w-36 max-w-full'} />
                    {i === 0 && <BadgeSkeleton className="w-10" />}
                  </div>
                  <Skeleton className={i % 2 === 0 ? 'h-4 w-32' : 'h-4 w-28'} />
                </TableCell>
                <TableCell><BadgeSkeleton className={i % 2 === 0 ? 'w-[72px]' : 'w-16'} /></TableCell>
                <TableCell><Skeleton className="h-4 w-32" /></TableCell>
                <TableCell>
                  {i === 2 ? <BadgeSkeleton className="w-12" /> : <Skeleton className="h-4 w-8" />}
                </TableCell>
                <TableCell><Skeleton className="h-4 w-20" /></TableCell>
                <TableCell className="text-right">
                  <div className="flex justify-end">
                    <ButtonSkeleton size="sm" className="w-12" />
                  </div>
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </div>
      <ul aria-hidden="true" className="divide-y lg:hidden">
        <li className="flex items-center gap-3 px-4 py-2">
          <Skeleton className="size-4 shrink-0 rounded-[4px]" />
          <Skeleton className="h-4 w-8" />
          <Skeleton className="ml-auto h-4 w-16" />
        </li>
        {Array.from({ length: rows }).map((_, i) => (
          <li key={i} className="flex gap-3 px-4 py-3">
            <Skeleton className="mt-1 size-4 shrink-0 rounded-[4px]" />
            <div className="min-w-0 flex-1">
              <div className="flex items-start justify-between gap-2">
                <div className="flex min-w-0 items-center gap-1">
                  <Skeleton className={i % 2 === 0 ? 'h-6 w-1/2 max-w-full' : 'h-6 w-3/5 max-w-full'} />
                  {i === 0 && <BadgeSkeleton className="w-8" />}
                </div>
                <Skeleton className="h-4 w-8 shrink-0" />
              </div>
              <Skeleton className="mt-1 h-4 w-3/4 max-w-full" />
              <div className="mt-2 flex flex-wrap items-center gap-2">
                <BadgeSkeleton className="w-16" />
                {i === 2 ? <BadgeSkeleton className="w-12" /> : <Skeleton className="h-4 w-8" />}
                <Skeleton className="h-4 w-36" />
              </div>
            </div>
          </li>
        ))}
      </ul>
    </>
  )
}

function InvitesSkeleton({ rows = 2 }: { rows?: number }) {
  return (
    <>
      <div aria-hidden="true" className="hidden lg:block">
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead><Skeleton className="h-4 w-12" /></TableHead>
              <TableHead><Skeleton className="h-4 w-12" /></TableHead>
              <TableHead><Skeleton className="h-4 w-10" /></TableHead>
              <TableHead><Skeleton className="h-4 w-10" /></TableHead>
              <TableHead className="text-right">
                <div className="flex justify-end"><Skeleton className="h-4 w-10" /></div>
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {Array.from({ length: rows }).map((_, i) => (
              <TableRow key={i}>
                <TableCell>
                  <Skeleton className={i % 2 === 0 ? 'h-5 w-48 max-w-full' : 'h-5 w-40 max-w-full'} />
                </TableCell>
                <TableCell><Skeleton className="h-5 w-24" /></TableCell>
                <TableCell><BadgeSkeleton className={i % 2 === 0 ? 'w-16' : 'w-14'} /></TableCell>
                <TableCell><Skeleton className="h-4 w-20" /></TableCell>
                <TableCell className="text-right">
                  <div className="flex justify-end">
                    <ButtonSkeleton size="sm" className="w-12" />
                    <ButtonSkeleton size="sm" className="w-12" />
                  </div>
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </div>
      <ul aria-hidden="true" className="divide-y lg:hidden">
        {Array.from({ length: rows }).map((_, i) => (
          <li key={i} className="px-1 py-3">
            <div className="flex items-start justify-between gap-2">
              <Skeleton className={i % 2 === 0 ? 'h-5 w-3/5 max-w-full' : 'h-5 w-1/2 max-w-full'} />
              <BadgeSkeleton className="w-16" />
            </div>
            <Skeleton className="mt-1 h-4 w-2/3 max-w-full" />
            <div className="mt-1 flex gap-1">
              <ButtonSkeleton size="sm" className="w-12" />
              <ButtonSkeleton size="sm" className="w-12" />
            </div>
          </li>
        ))}
      </ul>
    </>
  )
}

export default function AdminUsersPage() {
  const qc = useQueryClient()
  const [params, setParams] = useSearchParams()
  const [query, setQuery] = React.useState(params.get('query') ?? '')
  const [role, setRole] = React.useState(params.get('role') ?? '')
  const [status, setStatus] = React.useState(params.get('status') ?? '')
  const [page, setPage] = React.useState(Math.max(1, Number(params.get('page')) || 1))
  const [selected, setSelected] = React.useState<Set<number>>(new Set())
  const [inviteOpen, setInviteOpen] = React.useState(false)
  const [inviteEmail, setInviteEmail] = React.useState('')
  const [inviteApp, setInviteApp] = React.useState('')
  const [busy, setBusy] = React.useState(false)
  const [bulkOpen, setBulkOpen] = React.useState(false)
  const [showInvites, setShowInvites] = React.useState(false)
  const [bulkKind, setBulkKind] = React.useState<'ban' | 'unban' | 'password_reset' | 'session_revoke'>('ban')
  const [reason, setReason] = React.useState('')
  const [inviteAction, setInviteAction] = React.useState<string | null>(null)

  React.useEffect(() => {
    const p = new URLSearchParams()
    if (query) p.set('query', query)
    if (role) p.set('role', role)
    if (status) p.set('status', status)
    if (page > 1) p.set('page', String(page))
    setParams(p, { replace: true })
  }, [query, role, status, page, setParams])

  const apiParams = new URLSearchParams({ limit: String(PAGE), offset: String((page - 1) * PAGE) })
  if (query) apiParams.set('query', query)
  if (role) apiParams.set('role', role)
  if (status) apiParams.set('banned', status)

  const { data, isLoading, isError, refetch } = useQuery({
    queryKey: ['admin-users', query, role, status, page],
    queryFn: () => api.get<Page<AdminUser>>(`/admin/users?${apiParams}`),
    placeholderData: keepPreviousData,
  })
  const invites = useQuery({
    queryKey: ['admin-invites', query],
    queryFn: () => api.get<{ invites: AdminInvite[] }>(`/admin/users/invites?query=${encodeURIComponent(query)}`),
    enabled: showInvites,
    placeholderData: keepPreviousData,
  })

  const rows = data?.items ?? []
  const showSkeleton = useLoadingSkeleton(isLoading)
  const invitesSkeleton = useLoadingSkeleton(invites.isLoading)
  const allChecked = rows.length > 0 && rows.every((r) => selected.has(r.uid))

  function toggle(uid: number, on: boolean) {
    setSelected((prev) => {
      const next = new Set(prev)
      if (on) next.add(uid)
      else next.delete(uid)
      return next
    })
  }

  async function resendInvite(id: string) {
    setInviteAction(`resend:${id}`)
    try {
      await api.post(`/admin/users/invite/${id}/resend`, {})
      toast.success('已重发')
      await invites.refetch()
    } catch (err) {
      toast.error(err instanceof Error ? err.message : '重发失败')
    } finally {
      setInviteAction(null)
    }
  }

  async function revokeInvite(id: string) {
    setInviteAction(`revoke:${id}`)
    try {
      await api.post(`/admin/users/invite/${id}/revoke`, {})
      toast.success('已撤销')
      await invites.refetch()
    } catch (err) {
      toast.error(err instanceof Error ? err.message : '撤销失败')
    } finally {
      setInviteAction(null)
    }
  }

  async function invite() {
    setBusy(true)
    try {
      await api.post('/admin/users/invite', { email: inviteEmail.trim(), app: inviteApp })
      toast.success('邀请已发送')
      setInviteOpen(false)
      setInviteEmail('')
      await qc.invalidateQueries({ queryKey: ['admin-users'] })
      await qc.invalidateQueries({ queryKey: ['admin-invites'] })
    } catch (err) {
      toast.error(err instanceof Error ? err.message : '邀请发送失败，请重试')
    } finally {
      setBusy(false)
    }
  }

  async function bulk() {
    setBusy(true)
    try {
      const res = await api.post<{ succeeded: number; failed: number }>('/admin/users/bulk', {
        kind: bulkKind,
        uids: [...selected],
        app: '*',
        until: 0,
        reason: reason.trim(),
      })
      toast.success(`成功 ${res.succeeded ?? selected.size} 个，失败 ${res.failed ?? 0} 个`)
      setBulkOpen(false)
      setSelected(new Set())
      setReason('')
      await qc.invalidateQueries({ queryKey: ['admin-users'] })
    } catch (err) {
      toast.error(err instanceof Error ? err.message : '批量操作失败，请重试')
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="space-y-6">
      <PageHeader
        title="用户"
        actions={
          <Button onClick={() => setInviteOpen(true)}>
            <MailPlus /> 邀请用户
          </Button>
        }
      />

      <Card>
        <CardContent className="space-y-3 px-4 py-4 sm:px-6">
          <form
            className="flex flex-wrap gap-2"
            onSubmit={(e) => {
              e.preventDefault()
              setPage(1)
            }}
          >
            <div className="relative min-w-48 flex-1">
              <Search className="text-muted-foreground absolute top-1/2 left-3 size-4 -translate-y-1/2" />
              <Input
                aria-label="按邮箱片段或 uid 搜索"
                className="pl-9"
                placeholder="邮箱片段或 uid"
                value={query}
                onChange={(e) => {
                  setQuery(e.target.value)
                  setPage(1)
                }}
              />
            </div>
            <Select
              aria-label="角色筛选"
              className="w-36"
              value={role}
              onChange={(e) => {
                setRole(e.target.value)
                setPage(1)
              }}
            >
              <option value="">全部角色</option>
              <option value="user">普通用户</option>
              <option value="admin">项目管理员</option>
              <option value="super">平台管理员</option>
            </Select>
            <Select
              aria-label="状态筛选"
              className="w-32"
              value={status}
              onChange={(e) => {
                setStatus(e.target.value)
                setPage(1)
              }}
            >
              <option value="">全部状态</option>
              <option value="true">已封禁</option>
              <option value="false">正常</option>
            </Select>
          </form>

          <SavedViews
            storageKey="auth.views.users"
            state={{ query, role, status }}
            onApply={(v) => {
              setQuery(v.query ?? '')
              setRole(v.role ?? '')
              setStatus(v.status ?? '')
              setPage(1)
            }}
          />

          {selected.size > 0 && (
            <div className="bg-muted flex flex-wrap items-center gap-2 rounded-lg px-3 py-2">
              <SquareCheck className="size-4" />
              <span className="text-sm">已选 {selected.size} 人</span>
              <div className="flex-1" />
              <Button
                size="sm"
                variant="outline"
                onClick={() => {
                  setBulkKind('ban')
                  setBulkOpen(true)
                }}
              >
                <Ban /> 封禁
              </Button>
              <Button
                size="sm"
                variant="outline"
                onClick={() => {
                  setBulkKind('unban')
                  setBulkOpen(true)
                }}
              >
                <UserCheck /> 解除封禁
              </Button>
              <Button
                size="sm"
                variant="outline"
                onClick={() => {
                  setBulkKind('password_reset')
                  setBulkOpen(true)
                }}
              >
                <KeyRound /> 重置密码
              </Button>
              <Button
                size="sm"
                variant="outline"
                onClick={() => {
                  setBulkKind('session_revoke')
                  setBulkOpen(true)
                }}
              >
                <MonitorSmartphone /> 吊销所有会话
              </Button>
              <Button size="sm" variant="ghost" onClick={() => setSelected(new Set())}>
                清空
              </Button>
            </div>
          )}

          {showSkeleton ? (
            <UsersSkeleton rows={4} />
          ) : isError ? (
            <LoadError subject="用户列表" retry={refetch} />
          ) : rows.length === 0 ? (
            <EmptyState icon={Users} title="暂无匹配的用户" />
          ) : (
            <>
              <div className="hidden lg:block">
                <Table>
              <TableHeader>
                <TableRow>
                  <TableHead className="w-10">
                    <Checkbox
                      checked={allChecked}
                      onCheckedChange={(v) => {
                        if (v === true) setSelected(new Set(rows.map((r) => r.uid)))
                        else setSelected(new Set())
                      }}
                      aria-label="全选"
                    />
                  </TableHead>
                  <TableHead>账号</TableHead>
                  <TableHead>角色</TableHead>
                  <TableHead>安全</TableHead>
                  <TableHead>状态</TableHead>
                  <TableHead>注册</TableHead>
                  <TableHead className="text-right">操作</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {rows.map((u) => (
                  <TableRow key={u.uid}>
                    <TableCell>
                      <Checkbox
                        checked={selected.has(u.uid)}
                        onCheckedChange={(v) => toggle(u.uid, v === true)}
                        aria-label={`选择 ${u.email}`}
                      />
                    </TableCell>
                    <TableCell>
                      <Link to={`/web/admin/users/${u.uid}`} className="hover:underline">
                        <p className="flex items-center gap-2 font-medium">
                          {u.email}
                          {u.isRoot && <Badge variant="secondary">根</Badge>}
                        </p>
                        <p className="text-muted-foreground text-xs">
                          uid {u.uid}
                          {u.nickname ? ` · ${u.nickname}` : ''}
                        </p>
                      </Link>
                    </TableCell>
                    <TableCell>
                      <Badge variant={u.role === 'super' ? 'default' : u.role === 'admin' ? 'secondary' : 'outline'}>
                        {roleLabel(u.role)}
                      </Badge>
                    </TableCell>
                    <TableCell>
                      <span className="text-muted-foreground text-xs">
                        {u.totpEnabled ? '两步验证' : '无两步验证'} · {u.passkeyCount} 把 Passkey
                      </span>
                    </TableCell>
                    <TableCell>
                      {u.ban ? (
                        <Badge variant="destructive">封禁</Badge>
                      ) : (
                        <span className="text-muted-foreground text-xs">正常</span>
                      )}
                    </TableCell>
                    <TableCell className="text-muted-foreground text-xs">{dateOnly(u.createdAt)}</TableCell>
                    <TableCell className="text-right">
                      <Button variant="ghost" size="sm" asChild>
                        <Link to={`/web/admin/users/${u.uid}`}>详情</Link>
                      </Button>
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
                </Table>
              </div>

              <ul className="divide-y lg:hidden">
                <li className="flex items-center gap-3 px-4 py-2">
                  <Checkbox
                    checked={allChecked}
                    onCheckedChange={(v) => {
                      if (v === true) setSelected(new Set(rows.map((r) => r.uid)))
                      else setSelected(new Set())
                    }}
                    aria-label="全选"
                  />
                  <span className="text-muted-foreground text-xs">全选</span>
                  <span className="text-muted-foreground ml-auto text-xs">共 {rows.length} 人</span>
                </li>
                {rows.map((u) => (
                  <li key={u.uid} className="flex gap-3 px-4 py-3">
                    <Checkbox
                      className="mt-1"
                      checked={selected.has(u.uid)}
                      onCheckedChange={(v) => toggle(u.uid, v === true)}
                      aria-label={`选择 ${u.email}`}
                    />
                    <div className="min-w-0 flex-1">
                      <div className="flex items-start justify-between gap-2">
                        <Link
                          to={`/web/admin/users/${u.uid}`}
                          className="min-w-0 font-medium [overflow-wrap:anywhere] hover:underline"
                        >
                          {u.email}
                          {u.isRoot && <Badge variant="secondary" className="ml-2">根</Badge>}
                        </Link>
                        <Link
                          to={`/web/admin/users/${u.uid}`}
                          className="text-muted-foreground relative shrink-0 text-xs underline-offset-4 after:absolute after:-inset-3 after:content-[''] hover:underline"
                        >
                          详情
                        </Link>
                      </div>
                      <p className="text-muted-foreground mt-1 text-xs [overflow-wrap:anywhere]">
                        uid {u.uid}
                        {u.nickname ? ` · ${u.nickname}` : ''} · 注册 {dateOnly(u.createdAt)}
                      </p>
                      <div className="mt-2 flex flex-wrap items-center gap-2">
                        <Badge variant={u.role === 'super' ? 'default' : u.role === 'admin' ? 'secondary' : 'outline'}>
                          {roleLabel(u.role)}
                        </Badge>
                        {u.ban ? <Badge variant="destructive">封禁</Badge> : <span className="text-muted-foreground text-xs">正常</span>}
                        <span className="text-muted-foreground text-xs">
                          {u.totpEnabled ? '两步验证' : '无两步验证'} · {u.passkeyCount} 把 Passkey
                        </span>
                      </div>
                    </div>
                  </li>
                ))}
              </ul>
            </>
          )}

          {data && data.total > PAGE && (
            <Pagination page={page} pageSize={PAGE} total={data.total} onPage={setPage} />
          )}
        </CardContent>
      </Card>

      <Card>
        <CardContent className="px-4 py-4 sm:px-6">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div>
              <p className="text-sm font-medium">邀请记录</p>
              <p className="text-muted-foreground text-xs">24 小时内有效；重发会让旧链接立即失效。</p>
            </div>
            <Button variant="outline" size="sm" onClick={() => setShowInvites((v) => !v)}>
              {showInvites ? '收起' : '查看'}
            </Button>
          </div>
          {showInvites && (
            <div className="mt-3 overflow-x-auto">
              {invitesSkeleton ? (
                <InvitesSkeleton rows={2} />
              ) : invites.isError ? (
                <LoadError subject="邀请记录" retry={invites.refetch} />
              ) : (invites.data?.invites ?? []).length === 0 ? (
                <EmptyState
                  icon={MailPlus}
                  title="还没有邀请记录"
                  action={
                    <Button variant="outline" size="sm" onClick={() => setInviteOpen(true)}>
                      <MailPlus /> 邀请用户
                    </Button>
                  }
                  className="py-8"
                />
              ) : (
                <>
                  <div className="hidden lg:block">
                    <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead>邮箱</TableHead>
                      <TableHead>项目</TableHead>
                      <TableHead>状态</TableHead>
                      <TableHead>过期</TableHead>
                      <TableHead className="text-right">操作</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {invites.data!.invites.map((inv) => (
                      <TableRow key={inv.id}>
                        <TableCell className="text-sm">{inv.email}</TableCell>
                        <TableCell className="text-sm">{inv.app || '账号级'}</TableCell>
                        <TableCell>
                          <Badge
                            variant={
                              inv.state === 'pending'
                                ? 'warning'
                                : inv.state === 'accepted'
                                  ? 'success'
                                  : 'outline'
                            }
                          >
                            {inviteState(inv.state)}
                          </Badge>
                        </TableCell>
                        <TableCell className="text-muted-foreground text-xs">{dateOnly(inv.expiresAt)}</TableCell>
                        <TableCell className="text-right">
                          {inv.state === 'pending' && (
                            <>
                              <Button
                                variant="ghost"
                                size="sm"
                                disabled={inviteAction !== null}
                                onClick={() => void resendInvite(inv.id)}
                              >
                                {inviteAction === `resend:${inv.id}` && <Loader2 className="motion-safe:animate-spin" />}
                                重发
                              </Button>
                              <Button
                                variant="ghost"
                                size="sm"
                                className="text-destructive"
                                disabled={inviteAction !== null}
                                onClick={() => void revokeInvite(inv.id)}
                              >
                                {inviteAction === `revoke:${inv.id}` && <Loader2 className="motion-safe:animate-spin" />}
                                撤销
                              </Button>
                            </>
                          )}
                        </TableCell>
                      </TableRow>
                    ))}
                  </TableBody>
                    </Table>
                  </div>

                  <ul className="divide-y lg:hidden">
                    {invites.data!.invites.map((inv) => (
                      <li key={inv.id} className="px-1 py-3">
                        <div className="flex items-start justify-between gap-2">
                          <p className="min-w-0 text-sm [overflow-wrap:anywhere]">{inv.email}</p>
                          <Badge
                            className="shrink-0"
                            variant={
                              inv.state === 'pending'
                                ? 'warning'
                                : inv.state === 'accepted'
                                  ? 'success'
                                  : 'outline'
                            }
                          >
                            {inviteState(inv.state)}
                          </Badge>
                        </div>
                        <p className="text-muted-foreground mt-1 text-xs [overflow-wrap:anywhere]">
                          {inv.app || '账号级'} · 过期 {dateOnly(inv.expiresAt)}
                        </p>
                        {inv.state === 'pending' && (
                          <div className="mt-1 flex gap-1">
                            <Button
                              variant="ghost"
                              size="sm"
                              disabled={inviteAction !== null}
                              onClick={() => void resendInvite(inv.id)}
                            >
                              {inviteAction === `resend:${inv.id}` && <Loader2 className="motion-safe:animate-spin" />}
                              重发
                            </Button>
                            <Button
                              variant="ghost"
                              size="sm"
                              className="text-destructive"
                              disabled={inviteAction !== null}
                              onClick={() => void revokeInvite(inv.id)}
                            >
                              {inviteAction === `revoke:${inv.id}` && <Loader2 className="motion-safe:animate-spin" />}
                              撤销
                            </Button>
                          </div>
                        )}
                      </li>
                    ))}
                  </ul>
                </>
              )}
            </div>
          )}
        </CardContent>
      </Card>

      <Dialog open={inviteOpen} onOpenChange={setInviteOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>邀请用户</DialogTitle>
            <DialogDescription>发送 24 小时内有效的邀请链接。</DialogDescription>
          </DialogHeader>
          <div className="space-y-3">
            <div className="space-y-2">
              <Label htmlFor="invite-email">邮箱</Label>
              <Input id="invite-email" type="email" value={inviteEmail} onChange={(e) => setInviteEmail(e.target.value)} />
            </div>
            <div className="space-y-2">
              <Label htmlFor="invite-app">项目（可选）</Label>
              <Select id="invite-app" value={inviteApp} onChange={(e) => setInviteApp(e.target.value)}>
                <option value="">账号级邀请</option>
                {APPS.map((a) => (
                  <option key={a.key} value={a.key}>
                    {a.label}
                  </option>
                ))}
              </Select>
              <p className="text-muted-foreground text-xs">接受邀请后会加入该项目的登录名单。</p>
            </div>
          </div>
          <DialogFooter>
            <Button variant="outline" onClick={() => setInviteOpen(false)} disabled={busy}>
              取消
            </Button>
            <Button onClick={invite} disabled={busy || !inviteEmail.trim()}>
              {busy && <Loader2 className="motion-safe:animate-spin" />} 发送邀请
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={bulkOpen} onOpenChange={setBulkOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>
              {bulkKind === 'ban'
                ? '封禁'
                : bulkKind === 'unban'
                  ? '解除封禁'
                  : bulkKind === 'session_revoke'
                    ? '吊销所有会话'
                    : '重置密码'}{' '}
              {selected.size} 个账号？
            </DialogTitle>
            <DialogDescription>
              {bulkKind === 'ban'
                ? '封禁后这些账号无法登录任何项目，已有会话会被立即吊销。'
                : bulkKind === 'unban'
                  ? '解除后这些账号可以重新登录。'
                  : bulkKind === 'session_revoke'
                    ? '会吊销这些账号的全部登录会话；对方需要用密码重新登录。'
                    : '会为每个账号生成临时密码并发送通知邮件；临时密码只发到该用户邮箱，本页不显示。'}
            </DialogDescription>
          </DialogHeader>
          {bulkKind !== 'unban' && (
            <div className="space-y-2">
              <Label htmlFor="bulk-reason">原因（可选）</Label>
              <Input id="bulk-reason" value={reason} onChange={(e) => setReason(e.target.value)}  />
            </div>
          )}
          <DialogFooter>
            <Button variant="outline" onClick={() => setBulkOpen(false)} disabled={busy}>
              取消
            </Button>
            <Button variant={bulkKind === 'ban' ? 'destructive' : 'default'} onClick={bulk} disabled={busy}>
              {busy && <Loader2 className="motion-safe:animate-spin" />}
              {bulkKind === 'ban'
                ? '封禁账号'
                : bulkKind === 'unban'
                  ? '解除封禁'
                  : bulkKind === 'session_revoke'
                    ? '吊销所有会话'
                    : '重置密码'}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  )
}
