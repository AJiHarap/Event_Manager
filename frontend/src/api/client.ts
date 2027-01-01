export type Role = 'super_admin' | 'admin' | 'staff'

export interface MeResponse {
  id: string
  username: string
  email: string | null
  full_name: string
  role: Role
  totp_enabled: boolean
  mfa_verified: boolean
  mfa_setup_required: boolean
  must_change_pw: boolean
  csrf_token: string
  assigned_event_ids: string[]
}

export interface UserListItem {
  id: string
  username: string
  email: string | null
  full_name: string
  role: Role
  totp_enabled: boolean
  is_active: boolean
  last_login_at: string | null
  created_at: string
  assigned_event_ids: string[]
}

export interface TotpSetupResponse {
  manual_secret: string
  otpauth_uri: string
  qr_svg: string
}

export interface AuditLogItem {
  id: number
  actor_id: string | null
  event_id: string | null
  action: string
  entity_type: string
  entity_id: string | null
  metadata: Record<string, unknown>
  created_at: string
}

export interface RoomOption {
  id: string
  hotel_name: string
  room_name: string
  area_m2: number | null
  length_m: number | null
  width_m: number | null
  is_verified: boolean
}

export interface EventItem {
  id: string
  event_code: string
  name: string
  description: string | null
  room_id: string | null
  hotel_name: string | null
  room_name: string | null
  starts_at: string | null
  ends_at: string | null
  status: 'draft' | 'active' | 'archived'
  retention_delete_at: string | null
  guest_count: number
  created_at: string
  updated_at: string
}

export interface GuestItem {
  id: string
  event_id: string
  full_name: string
  institution: string | null
  category: 'vvip' | 'vip' | 'regular' | 'media' | 'committee'
  phone: string | null
  notes: string | null
  invitation_code: string
  seat_id: string | null
  seat_label: string | null
  checked_in_at: string | null
  created_at: string
}

export interface ImportRowError {
  row: number
  message: string
}

export interface ImportGuestResponse {
  dry_run: boolean
  total_valid: number
  inserted: number
  errors: ImportRowError[]
}

export class ApiError extends Error {
  status: number
  code: string

  constructor(status: number, code: string, message: string) {
    super(message)
    this.status = status
    this.code = code
  }
}

let csrfToken = ''

export function getCsrfToken(): string {
  return csrfToken
}

export function setCsrfToken(token: string) {
  csrfToken = token
}

export async function apiFetch<T>(path: string, init: RequestInit = {}): Promise<T> {
  const method = (init.method || 'GET').toUpperCase()
  const headers = new Headers(init.headers)
  const isFormData = typeof FormData !== 'undefined' && init.body instanceof FormData

  if (init.body && !isFormData && !headers.has('Content-Type')) {
    headers.set('Content-Type', 'application/json')
  }
  if (method !== 'GET' && method !== 'HEAD' && csrfToken) {
    headers.set('X-CSRF-Token', csrfToken)
  }

  const res = await fetch(`/api${path}`, {
    ...init,
    method,
    headers,
    credentials: 'include',
  })

  if (!res.ok) {
    let message = 'Terjadi kesalahan pada server'
    let code = 'error'
    try {
      const data = await res.json()
      if (data && typeof data.error === 'string') message = data.error
      if (data && typeof data.code === 'string') code = data.code
    } catch {
      // keep default Indonesian message
    }
    throw new ApiError(res.status, code, message)
  }

  return (await res.json()) as T
}
