import * as React from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from 'react-router-dom'
import { ArrowLeftRight, CircleCheck, Loader2, ShieldAlert } from 'lucide-react'
import { api, ApiError } from '@/lib/api'
import type { OAuthInfo } from '@/lib/types'
import { useAuth } from '@/lib/auth'
import { useProfile } from '@/lib/queries'
import { AVATAR_PALETTE, avatarDataUrl, initials } from '@/lib/format'
import { Avatar, AvatarFallback, AvatarImage } from '@/components/ui/avatar'
import { AuthLayout } from '@/components/layout/auth-layout'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Skeleton } from '@/components/ui/skeleton'
import { useLoadingSkeleton } from '@/lib/use-loading'

function submitDecision(tx: string, decision: 'allow' | 'deny') {
  const form = document.createElement('form')
  form.method = 'POST'
  form.action = '/oauth/authorize/confirm'
  for (const [name, value] of Object.entries({ tx, decision })) {
    const input = document.createElement('input')
    input.type = 'hidden'
    input.name = name
    input.value = value
    form.appendChild(input)
  }
  document.body.appendChild(form)
  form.submit()
}

function initial(value: string): string {
  return (value.trim()[0] ?? 'A').toUpperCase()
}

// 应用图标用品牌登记表里的站内图标（/brand/<App>-icon.svg），加载失败再退回首字方块。
function AppBadge({ icon, name }: { icon?: string; name: string }) {
  const [failed, setFailed] = React.useState(false)
  if (icon && !failed) {
    return (
      <img
        src={icon}
        alt=""
        width={44}
        height={44}
        className="mark-shadow size-11 shrink-0 rounded-xl"
        onError={() => setFailed(true)}
      />
    )
  }
  return (
    <div className="bg-primary/10 text-primary grid size-11 shrink-0 place-items-center rounded-xl text-lg font-semibold">
      {initial(name)}
    </div>
  )
}

function AccountRow({
  email,
  name,
  avatarImage,
  color,
  onSwitch,
  switching = false,
}: {
  email: string
  name: string
  avatarImage?: string
  color: string
  onSwitch?: () => void
  switching?: boolean
}) {
  return (
    <div className="flex items-center gap-3 rounded-lg border px-3 py-2">
      <Avatar className="size-8">
        <AvatarImage src={avatarImage} alt="" />
        <AvatarFallback style={{ background: color, color: '#fff' }}>{initials(name)}</AvatarFallback>
      </Avatar>
      <div className="min-w-0 flex-1">
        <p className="text-muted-foreground text-xs">当前账号</p>
        <p className="truncate text-sm font-medium">{email}</p>
      </div>
      {onSwitch && (
        <Button variant="ghost" size="sm" onClick={onSwitch} disabled={switching}>
          {switching ? <Loader2 className="motion-safe:animate-spin" /> : <ArrowLeftRight />}
          切换账号
        </Button>
      )}
    </div>
  )
}

export function ConsentCard({
  data,
  isLoading,
  error,
  next,
}: {
  data?: OAuthInfo
  isLoading: boolean
  error: Error | null
  next: string
}) {
  const showSkeleton = useLoadingSkeleton(isLoading, 300, 200)
  const { session, logout, loggingOut: switching } = useAuth()
  const { data: profile } = useProfile(!!session)
  const [submitting, setSubmitting] = React.useState(false)

  function decide(decision: 'allow' | 'deny') {
    if (submitting) return
    setSubmitting(true)
    submitDecision(data!.tx, decision)
  }

  // 保留原始授权参数。重新登录后，服务端为新账号和会话创建独立的授权事务。
  function switchAccount() {
    return logout(next)
  }

  // 200ms 内回来的请求（同机接口的常态）不画骨架：卡片一次成型，不会先短后长。
  const pending = isLoading && !showSkeleton
  const appName = data?.appName || data?.app
  const errInfo = error instanceof ApiError ? error : null
  // 错误回执带上了事务里的应用身份：拒绝页也按「应用名」返回，而不是裸域名。
  const errName = errInfo?.appName || errInfo?.app || ''
  // 只有服务端确认过的授权事务才能提供外部返回入口；原生 App 的托管回调不是外部网站。
  const errHost = errInfo?.redirectHost || ''
  const errNative = errInfo?.native === true
  const errOrigin = errHost && !errNative ? `https://${errHost}` : null
  // 返回按钮写应用名；没有应用名退到域名，再没有就回 Auth 控制台。
  // 名称与域名需要并列展示时单独写「名称（域名）」，不混在返回按钮里。
  const backLabel = errName
    ? `返回 ${errName}`
    : errHost
      ? `返回 ${errHost}`
      : '返回 Auth 控制台'
  // 账号头像沿用控制台那一套：有图用图，没图用昵称首字 + 主题色。
  const email = data?.email || session?.email || ''
  const avatarName = profile?.nickname?.trim() || email.split('@')[0] || ''
  const avatarColor = AVATAR_PALETTE[profile?.avatarColor ?? 0] ?? AVATAR_PALETTE[0]
  const avatarImage = avatarDataUrl(profile?.avatarImage)
  // 403 = 被门禁挡住（封禁 / 项目白名单 / 策略），不是表单或网络错误：
  // 单独一套「无权限」说明，而不是把红色报错塞在授权卡片里。
  const denied = errInfo?.status === 403 || errInfo?.reason === 'policy'
  const needsLogin = errInfo?.status === 401

  if (pending) {
    // 加载态整页留白（不先画品牌），就绪后品牌+卡片一起上浮。
    return <div className="auth-bg min-h-dvh" />
  }

  return (
    <AuthLayout wide>
      <Card>
        <CardHeader>
          {showSkeleton ? (
            // 加载态与真实头部同构：44px 图标 + text-xl 标题（28px）+ text-sm 说明（20px），无额外间距。
            <div className="flex items-center gap-3">
              <Skeleton className="size-11 shrink-0 rounded-xl" />
              <div className="min-w-0 flex-1">
                <Skeleton className="h-7 w-32" />
                <Skeleton className="h-5 w-40" />
              </div>
            </div>
          ) : appName ? (
            <div className="flex items-center gap-3">
              <AppBadge icon={data?.icon} name={appName} />
              <div className="min-w-0">
                <CardTitle className="text-xl">{appName}</CardTitle>
                <CardDescription>请求访问账号</CardDescription>
              </div>
            </div>
          ) : denied ? (
            <div className="flex items-center gap-3">
              <div className="bg-muted text-muted-foreground grid size-11 shrink-0 place-items-center rounded-xl">
                <ShieldAlert className="size-5" />
              </div>
              <div className="min-w-0">
                <CardTitle className="text-xl">没有访问权限</CardTitle>
              </div>
            </div>
          ) : (
            <>
              <CardTitle className="text-xl">授权登录</CardTitle>
            </>
          )}
        </CardHeader>
        <CardContent className="space-y-4">
          {showSkeleton ? (
            // 与真实内容逐块对齐（账号行 / 权限 / 按钮），
            // 否则卡片会先短后长，整屏居中再跳一次。
            <div aria-busy="true" className="space-y-4">
              {/* AccountRow：rounded-lg border px-3 py-2 + size-8 头像 + 两行文字 + 切换按钮 */}
              <div className="flex items-center gap-3 rounded-lg border px-3 py-2">
                <Skeleton className="size-8 shrink-0 rounded-full" />
                <div className="min-w-0 flex-1">
                  <Skeleton className="h-4 w-16" />
                  <Skeleton className="h-5 w-40" />
                </div>
                <Skeleton className="h-10 w-24 shrink-0 rounded-md sm:h-8" />
              </div>
              {/* 权限：text-sm 标题 + 两行 16px 图标与 text-sm 文案 */}
              <div className="space-y-2">
                <Skeleton className="h-5 w-24" />
                <ul className="space-y-2">
                  {[0, 1].map((i) => (
                    <li key={i} className="flex items-start gap-2">
                      <Skeleton className="mt-1 size-4 shrink-0 rounded-full" />
                      <Skeleton className={i === 0 ? 'h-5 w-2/3' : 'h-5 w-1/2'} />
                    </li>
                  ))}
                </ul>
              </div>
              {/* 按钮窄屏是两条通栏（40px），桌面等分两列（36px），骨架跟着同一套尺寸走。 */}
              <div className="flex flex-col-reverse gap-2 sm:grid sm:grid-cols-2">
                <Skeleton className="h-10 w-full sm:h-9" />
                <Skeleton className="h-10 w-full sm:h-9" />
              </div>
            </div>
          ) : error ? (
            needsLogin ? (
              <div className="space-y-3">
                <Alert variant="destructive">
                  <ShieldAlert className="size-4" />
                  <AlertDescription>{error.message}</AlertDescription>
                </Alert>
                <Button asChild className="w-full">
                  <Link to={`/web/login?next=${encodeURIComponent(next)}`}>登录</Link>
                </Button>
              </div>
            ) : denied ? (
              <div className="space-y-4">
                <p className="bg-muted/50 rounded-md border px-3 py-3 text-sm">{error.message}</p>
                <AccountRow email={email} name={avatarName} avatarImage={avatarImage} color={avatarColor} />
                <div className="flex flex-col-reverse gap-2 sm:grid sm:grid-cols-2">
                  {errOrigin ? (
                    <Button variant="outline" className="w-full" asChild>
                      <a href={errOrigin}>{backLabel}</a>
                    </Button>
                  ) : (
                    <Button variant="outline" className="w-full" asChild>
                      <Link to="/web/console">返回 Auth 控制台</Link>
                    </Button>
                  )}
                  <Button className="w-full" onClick={() => void switchAccount()} disabled={switching}>
                    {switching ? <Loader2 className="motion-safe:animate-spin" /> : <ArrowLeftRight />}
                    切换账号
                  </Button>
                </div>
                <p className="text-muted-foreground text-center text-xs">
                  权限由管理员分配；可切换账号或联系 service@horatio.cn。
                </p>
              </div>
            ) : (
              <div className="space-y-3">
                <Alert variant="destructive">
                  <ShieldAlert className="size-4" />
                  <AlertDescription>{error.message}</AlertDescription>
                </Alert>
                {errOrigin ? (
                  <Button asChild className="w-full">
                    <a href={errOrigin}>{backLabel} 重新发起</a>
                  </Button>
                ) : (
                  <Button variant="outline" className="w-full" asChild>
                    <Link to="/web/console">返回 Auth 控制台</Link>
                  </Button>
                )}
              </div>
            )
          ) : data ? (
            <>
              <AccountRow
                email={email}
                name={avatarName}
                avatarImage={avatarImage}
                color={avatarColor}
                onSwitch={() => void switchAccount()}
                switching={switching}
              />

              <div className="space-y-2">
                <p className="text-sm font-medium">将授予的权限</p>
                <ul className="space-y-2">
                  {(data.scopes?.length ? data.scopes : ['账号标识（uid）', '邮箱地址']).map((s) => (
                    <li key={s} className="flex items-start gap-2 text-sm">
                      <CircleCheck className="text-success mt-1 size-4 shrink-0" />
                      <span>{s}</span>
                    </li>
                  ))}
                </ul>
              </div>

              <div className="flex flex-col-reverse gap-2 sm:grid sm:grid-cols-2">
                <Button disabled={switching || submitting} variant="outline" className="w-full" onClick={() => decide('deny')}>
                  拒绝授权
                </Button>
                <Button disabled={switching || submitting} className="w-full" onClick={() => decide('allow')}>允许授权</Button>
              </div>
            </>
          ) : null}
        </CardContent>
      </Card>
    </AuthLayout>
  )
}

export default function AuthorizePage() {
  const search = window.location.search.replace(/^\?/, '')
  const { data, isLoading, error } = useQuery({
    queryKey: ['oauth-info', search],
    queryFn: () => api.get<OAuthInfo>(`/oauth/authorize?format=json&${search}`, { reauth: false }),
    retry: false,
    enabled: !!search,
  })

  if (!search) {
    return (
      <AuthLayout>
        <Card>
          <CardHeader>
            <CardTitle className="text-xl">授权链接不完整</CardTitle>
            <CardDescription>请回到应用重新登录。</CardDescription>
          </CardHeader>
          <CardContent>
            <Button className="w-full" asChild>
              <Link to="/web/console">返回 Auth 控制台</Link>
            </Button>
          </CardContent>
        </Card>
      </AuthLayout>
    )
  }

  return (
    <ConsentCard
      data={data}
      isLoading={isLoading}
      error={error as Error | null}
      next={`/oauth/authorize?${search}`}
    />
  )
}
