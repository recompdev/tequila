export type LogLevel = 'info' | 'warn' | 'error'

export function logLevel(source: string, text: string): LogLevel | null
