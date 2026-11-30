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
  /** New passwords: show the length rule on focus / while short; never reserve a blank line. */
  minLength?: number
  /** Extra one-line note (e.g. a consequence) for fields without a length rule. */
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
  const [focused, setFocused] = React.useState(false)
  const length = Array.from(value).length
  const showRule = minLength !== undefined && (focused || length > 0) && length < minLength
  const message = showRule ? `至少 ${minLength} 位` : !minLength && hint ? hint : null
  const hintId = id ? `${id}-hint` : undefined
  return (
    <div className="space-y-2">
      <Label htmlFor={id}>{label}</Label>
      <PasswordInput
        {...props}
        id={id}
        fieldLabel={label}
        minLength={minLength}
        value={value}
        onChange={(e) => onValueChange(e.target.value)}
        onFocus={() => setFocused(true)}
        onBlur={() => setFocused(false)}
        aria-describedby={message ? hintId : undefined}
      />
      {message ? (
        <p id={hintId} className="text-muted-foreground text-xs" aria-live="polite">
          {message}
        </p>
      ) : null}
    </div>
  )
}
