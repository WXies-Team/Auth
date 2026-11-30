import * as React from 'react'
import { Eye, EyeOff } from 'lucide-react'
import { Input } from './input'
import { cn } from '@/lib/utils'

export function PasswordInput({
  className,
  fieldLabel = '密码',
  ...props
}: React.ComponentProps<typeof Input> & { fieldLabel?: string }) {
  const [visible, setVisible] = React.useState(false)
  return (
    <div className="relative">
      <Input
        type={visible ? 'text' : 'password'}
        className={cn('pr-10', className)}
        autoCapitalize="none"
        autoCorrect="off"
        spellCheck={false}
        {...props}
      />
      <button
        type="button"
        onClick={() => setVisible((v) => !v)}
        aria-label={visible ? `隐藏${fieldLabel}` : `显示${fieldLabel}`}
        aria-controls={props.id}
        title={visible ? `隐藏${fieldLabel}` : `显示${fieldLabel}`}
        className="text-muted-foreground hover:text-foreground absolute inset-y-0 right-0 flex w-10 items-center justify-center"
      >
        <span key={visible ? 'off' : 'on'} className="icon-swap inline-flex">
          {visible ? <EyeOff className="size-4" /> : <Eye className="size-4" />}
        </span>
      </button>
    </div>
  )
}
