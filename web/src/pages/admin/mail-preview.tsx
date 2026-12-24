import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { APPS } from '@/lib/apps'
import { api } from '@/lib/api'
import { PageHeader } from '@/components/ui/page-header'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { LoadError } from '@/components/ui/load-error'
import { Select } from '@/components/ui/select'
import { Skeleton } from '@/components/ui/skeleton'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'

const purposes = {
  register: '注册', login: '登录', reset: '重置密码', login_2fa: '登录两步验证',
  delete: '注销账号', change: '修改密码', email_change: '更换邮箱',
}

export default function MailPreviewPage() {
  const [app, setApp] = useState('Auth')
  const [purpose, setPurpose] = useState('login')
  const preview = useQuery({
    queryKey: ['mail-preview', app, purpose],
    queryFn: ({ signal }) => api.get<{ subject: string; html: string; text: string }>(
      `/admin/mail/preview?${new URLSearchParams({ app, purpose })}`, { signal },
    ),
  })
  return (
    <div className="space-y-6">
      <PageHeader title="邮件预览" description="预览不会发送邮件。" />
      <div className="grid gap-3 sm:grid-cols-2">
        <label className="space-y-2 text-sm">应用
          <Select value={app} onChange={(e) => setApp(e.target.value)}>
            <option>Auth</option>
            {APPS.map(({ key, label }) => <option key={key} value={key}>{label}</option>)}
          </Select>
        </label>
        <label className="space-y-2 text-sm">用途
          <Select value={purpose} onChange={(e) => setPurpose(e.target.value)}>
            {Object.entries(purposes).map(([key, label]) => <option key={key} value={key}>{label}</option>)}
          </Select>
        </label>
      </div>
      <Tabs defaultValue="html" className="space-y-4">
        <TabsList aria-label="预览格式">
          <TabsTrigger value="html">HTML</TabsTrigger>
          <TabsTrigger value="mobile">窄屏</TabsTrigger>
          <TabsTrigger value="text">纯文本</TabsTrigger>
        </TabsList>
        {preview.isLoading ? (
          <Card aria-busy="true">
            <CardHeader>
              <Skeleton className="h-4 w-2/3" />
            </CardHeader>
            <CardContent>
              <Skeleton className="h-[60dvh] w-full rounded-lg border" />
            </CardContent>
          </Card>
        ) : preview.isError || !preview.data ? (
          <Card>
            <CardContent className="p-0">
              <LoadError subject="邮件预览" retry={preview.refetch} />
            </CardContent>
          </Card>
        ) : (
          <Card>
            <CardHeader><CardTitle aria-live="polite">{preview.data.subject}</CardTitle></CardHeader>
            <CardContent>
              {['html', 'mobile'].map((mode) => (
                <TabsContent key={mode} value={mode}>
                  <iframe title="邮件正文" sandbox="" referrerPolicy="no-referrer" srcDoc={preview.data.html}
                    className={`mx-auto h-[60dvh] w-full rounded-lg border bg-white ${mode === 'mobile' ? 'max-w-sm' : ''}`} />
                </TabsContent>
              ))}
              <TabsContent value="text">
                <pre className="whitespace-pre-wrap text-sm [overflow-wrap:anywhere]">{preview.data.text}</pre>
              </TabsContent>
            </CardContent>
          </Card>
        )}
      </Tabs>
    </div>
  )
}
