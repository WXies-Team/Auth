import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { api } from './api'
import type { AuditRow, Page } from './types'

const ACTION_LABEL: Record<string, string> = {
  'login.success': '登录成功',
  'login.fail': '登录失败',
  'password.change': '修改密码',
  'password.reset': '重置密码',
  'email.change': '修改邮箱',
  'user.email_change': '修改邮箱',
  'passkey.create': '添加 Passkey',
  'passkey.rename': '重命名 Passkey',
  'passkey.delete': '删除 Passkey',
  'totp.setup': '开始绑定两步验证',
  'totp.enable': '开启两步验证',
  'totp.disable': '关闭两步验证',
  'recovery.generate': '重新生成恢复码',
  'recovery.consume': '使用恢复码',
  reauth: '重新验证',
  'profile.update': '更新资料',
  'session.kick': '退出设备',
  'account.delete_requested': '申请注销账号',
  'account.delete_cancelled': '撤销注销申请',
  'account.delete': '注销账号',
  'user.invite': '发出邀请',
  'user.invite_resend': '重发邀请',
  'user.invite_revoke': '撤销邀请',
  'user.invite_accept': '接受邀请',
  'user.ban': '封禁账号',
  'user.unban': '解除封禁',
  'user.profile_reset': '重置资料',
  'admin.user.role_change': '管理员调整角色',
  'admin.role.change': '管理员调整角色',
  'admin.role.grant': '授予项目管理员',
  'admin.role.revoke': '回收项目管理员',
  'admin.user.session_revoke': '管理员吊销会话',
  'admin.session.revoke': '管理员吊销会话',
  'admin.config.set': '管理员修改配置',
  'admin.bulk_action': '管理员批量操作',
  'admin.oauth_client.write': '管理员配置 OAuth 客户端',
  'admin.mfa.reset': '管理员重置两步验证',
  'admin.audit.view': '管理员查看审计',
  'project.access_grant': '加入项目',
  'project.access_revoke': '移出项目',
  'project.restrict_on': '项目改为仅限受邀',
  'project.restrict_off': '项目改为开放登录',
  'oauth.consent_grant': '授权应用',
  'oauth.consent_revoke': '撤销应用授权',
  'internal.ensure': '存量账号并入',
  logout: '退出登录',
  register: '注册账号',
}

export function actionLabel(action: string) {
  return ACTION_LABEL[action] ?? action
}

export const PAGE = 20

export function useSecurityLog(page = 1) {
  return useQuery({
    staleTime: 0,
    placeholderData: keepPreviousData,
    queryKey: ['security-log', page],
    queryFn: () => api.get<Page<AuditRow>>(`/api/security-log?limit=${PAGE}&offset=${(page - 1) * PAGE}`),
  })
}
