import { Link } from 'react-router-dom'
import {
  Activity,
  ArrowRight,
  CircleCheck,
  Fingerprint,
  KeyRound,
  MonitorSmartphone,
  ShieldCheck,
  TriangleAlert,
} from 'lucide-react'
import { useAuth } from '@/lib/auth'
import { usePasskeys, useSessions, useTotp } from '@/lib/queries'
import { appLabel, dateTime, relativeTime } from '@/lib/format'
import { PageHeader } from '@/components/ui/page-header'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { LoadError } from '@/components/ui/load-error'
import { Skeleton } from '@/components/ui/skeleton'
import { useLoadingSkeleton } from '@/lib/use-loading'
import { Separator } from '@/components/ui/separator'

export default function ConsolePage() {
  const { session, logout, loggingOut } = useAuth()
  const totp = useTotp()
  const passkeys = usePasskeys()
  const sessions = useSessions()
  const sessionsSkeleton = useLoadingSkeleton(sessions.isLoading)

  if (!session) return null

  const totpOn = totp.data?.enabled ?? session.totpEnabled
  const passkeyCount = passkeys.data?.length ?? session.passkeyCount
  const recent = sessions.data?.sessions?.[0]

  const items = [
    {
      title: '密码',
      desc: session.passwordSet ? '已设置' : '未设置',
      on: session.passwordSet,
      href: '/web/console/account',
      icon: KeyRound,
    },
    {
      title: '两步验证',
      desc: totpOn
        ? `已开启${totp.data?.recoveryLeft != null ? ` · 恢复码剩 ${totp.data.recoveryLeft} 枚` : ''}`
        : !passkeyCount && (session.role === 'admin' || session.role === 'super')
          ? '未开启，管理后台不可用'
          : '未开启',
      on: totpOn,
      href: '/web/console/security',
      icon: ShieldCheck,
    },
    {
      title: 'Passkey',
      desc: passkeyCount > 0 ? `${passkeyCount} 把` : '未添加',
      on: passkeyCount > 0,
      href: '/web/console/passkeys',
      icon: Fingerprint,
    },
  ]

  return (
    <div className="space-y-6">
      <PageHeader
        title="概览"
        actions={
          <Button variant="outline" disabled={loggingOut} onClick={() => void logout()}>
            {loggingOut ? '正在退出' : '退出登录'}
          </Button>
        }
      />

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-3">
        <Card className="lg:col-span-2">
          <CardHeader>
            <CardTitle>账号安全</CardTitle>
            {totpOn && totp.data?.recoveryLeft === 0 && (
              <CardDescription>恢复码已用完，请在两步验证中重新生成。</CardDescription>
            )}
          </CardHeader>
          <CardContent className="space-y-4">
            <div className="space-y-1">
              {items.map((it) => (
                <Link
                  key={it.title}
                  to={it.href}
                  className="hover:bg-muted -mx-2 flex items-center gap-3 rounded-lg px-2 py-3"
                >
                  <div className="bg-muted flex size-9 items-center justify-center rounded-md">
                    <it.icon className="size-4" />
                  </div>
                  <div className="min-w-0 flex-1">
                    <p className="flex flex-wrap items-center gap-2 text-sm font-medium">
                      {it.title}
                      {it.on ? (
                        <Badge variant="success">
                          <CircleCheck className="size-3" /> 已启用
                        </Badge>
                      ) : (
                        <Badge variant="warning">
                          <TriangleAlert className="size-3" /> 未启用
                        </Badge>
                      )}
                    </p>
                    <p className="text-muted-foreground text-xs">{it.desc}</p>
                  </div>
                  <ArrowRight className="text-muted-foreground size-4" />
                </Link>
              ))}
            </div>
          </CardContent>
        </Card>

        <Card>
          <CardHeader>
            <CardTitle>最近登录</CardTitle>
          </CardHeader>
          <CardContent className="space-y-3">
            {sessionsSkeleton ? (
              <div className="space-y-3" aria-hidden="true">
                <div className="flex flex-wrap items-center gap-2">
                  <Skeleton className="size-4 shrink-0 rounded-sm" />
                  <Skeleton className="h-5 w-2/5" />
                  <Skeleton className="h-[26px] w-10 shrink-0 rounded-md" />
                </div>
                <Skeleton className="h-4 w-3/4" />
                <Skeleton className="h-4 w-2/3" />
              </div>
            ) : !sessions.data ? (
              <LoadError subject="最近登录" retry={sessions.refetch} />
            ) : recent ? (
              <>
                <div className="flex flex-wrap items-center gap-2">
                  <MonitorSmartphone className="text-muted-foreground size-4 shrink-0" />
                  <p className="min-w-0 text-sm font-medium [overflow-wrap:anywhere]">{recent.device || '未知设备'}</p>
                  {recent.current && <Badge variant="secondary">本机</Badge>}
                </div>
                <p className="text-muted-foreground text-xs [overflow-wrap:anywhere]">
                  {relativeTime(recent.lastSeenAt)} · {recent.ip}
                  {recent.ipRegion ? ` · ${recent.ipRegion}` : ''}
                </p>
                <p className="text-muted-foreground text-xs [overflow-wrap:anywhere]">
                  {appLabel(recent.app)} · 首次登录 {dateTime(recent.createdAt)}
                </p>
              </>
            ) : (
              <p className="text-muted-foreground text-sm">只有当前这台设备有登录会话。</p>
            )}
            <Separator />
            <Button variant="outline" className="w-full" asChild>
              <Link to="/web/console/sessions">
                <MonitorSmartphone /> 管理登录会话
              </Link>
            </Button>
          </CardContent>
        </Card>
      </div>

      <div className="grid grid-cols-1 gap-4 sm:grid-cols-3">
        <Link to="/web/console/passkeys" className="group">
          <Card className="hover:border-primary/40 h-full transition-colors duration-[var(--motion-fast)] ease-[var(--ease-standard)]">
            <CardHeader>
              <Fingerprint className="text-muted-foreground size-5" />
              <CardTitle>{passkeyCount > 0 ? '管理 Passkey' : '添加 Passkey'}</CardTitle>
              <CardDescription>
                {passkeyCount > 0 ? `已添加 ${passkeyCount} 把` : '用指纹、面容或安全密钥免密登录。'}
              </CardDescription>
            </CardHeader>
          </Card>
        </Link>
        <Link to="/web/console/security" className="group">
          <Card className="hover:border-primary/40 h-full transition-colors duration-[var(--motion-fast)] ease-[var(--ease-standard)]">
            <CardHeader>
              <ShieldCheck className="text-muted-foreground size-5" />
              <CardTitle>{totpOn ? '管理两步验证' : '开启两步验证'}</CardTitle>
              {totpOn && totp.data && <CardDescription>恢复码剩 {totp.data.recoveryLeft} 枚</CardDescription>}
            </CardHeader>
          </Card>
        </Link>
        <Link to="/web/console/activity" className="group">
          <Card className="hover:border-primary/40 h-full transition-colors duration-[var(--motion-fast)] ease-[var(--ease-standard)]">
            <CardHeader>
              <Activity className="text-muted-foreground size-5" />
              <CardTitle>查看安全活动</CardTitle>
              <CardDescription>登录与凭证变更记录。</CardDescription>
            </CardHeader>
          </Card>
        </Link>
      </div>
    </div>
  )
}
