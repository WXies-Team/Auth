import * as React from 'react'
import { Label } from './label'
import { PasswordInput } from './password-input'

type PasswordFieldProps = Omit<
  React.ComponentProps<typeof PasswordInput>,
  'value' | 'onChange' | 'fieldLabel'
> & {
  label: string
  value: string
  onValueChange: (value: string) => void
  /** New passwords: reserves one line under the field and shows the rule only while 1..min-1. */
  minLength?: number
  /** Extra one-line note (e.g. a consequence). Hidden while the length rule is showing. */
  hint?: string
}

export function PasswordField({
  id,
  label,
  value,
  onValueChange,
  minLength,
  hint,
  ...props
}: PasswordFieldProps) {
  const length = Array.from(value).length
  const rule = minLength && length > 0 && length < minLength ? `至少 ${minLength} 位` : null
  const message = rule ?? hint ?? null
  const hintId = id ? `${id}-hint` : undefined
  return (
    <div className="space-y-2">
      <Label htmlFor={id}>{label}</Label>
      <PasswordInput
        id={id}
        fieldLabel={label}
        minLength={minLength}
        value={value}
        onChange={(e) => onValueChange(e.target.value)}
        aria-describedby={message ? hintId : undefined}
        {...props}
      />
      {minLength ? (
        <p id={hintId} className="text-muted-foreground min-h-4 text-xs" aria-live="polite">
          {rule}
        </p>
      ) : message ? (
        <p id={hintId} className="text-muted-foreground min-h-4 text-xs">
          {message}
        </p>
      ) : null}
    </div>
  )
}
