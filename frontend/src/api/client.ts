import { computed, ref } from 'vue'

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

export interface RoomDetail {
  id: string
  hotel_id: string
  name: string
  area_m2: number | null
  length_m: number | null
  width_m: number | null
  is_verified: boolean
  notes: string | null
  created_at: string
  updated_at: string
}

export interface HotelWithRooms {
  id: string
  name: string
  address: string | null
  city: string
  created_at: string
  updated_at: string
  rooms: RoomDetail[]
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

export interface SeatInfo {
  id: string
  table_id: string
  seat_number: number
  label: string
  guest_id: string | null
  guest_name: string | null
  guest_category: string | null
  guest_institution: string | null
}

export interface TableWithSeats {
  id: string
  event_id: string
  label: string
  shape: 'round' | 'rect' | 'u_shape' | 'row'
  is_vip: boolean
  x_m: number
  y_m: number
  width_m: number
  height_m: number
  rotation_deg: number
  seat_count: number
  seats: SeatInfo[]
}

export interface UnassignedGuest {
  id: string
  full_name: string
  institution: string | null
  category: string
  invitation_code: string
}

export interface SeatingOverview {
  event_id: string
  event_name: string
  room_id: string | null
  room_name: string | null
  hotel_name: string | null
  room_length_m: number
  room_width_m: number
  stage_json: { x_m?: number; y_m?: number; width_m?: number; height_m?: number; label?: string }
  tables: TableWithSeats[]
  unassigned_guests: UnassignedGuest[]
  total_seats: number
  occupied_seats: number
}

export interface InvitationFields {
  title?: string
  subtitle?: string
  greeting?: string
  footer?: string
  accent_color?: string
  secondary_color?: string
  show_institution?: boolean
  show_category?: boolean
  show_seat?: boolean
  show_date?: boolean
  show_venue?: boolean
}

export interface InvitationDesign {
  event_id: string
  width_mm: number
  height_mm: number
  orientation: 'portrait' | 'landscape'
  fields_json: InvitationFields
  back_config_json: { note?: string }
  updated_at: string
}

export interface PrintableGuestCard {
  guest_id: string
  full_name: string
  institution: string | null
  category: string
  invitation_code: string
  seat_label: string | null
  qr_svg: string
}

export interface BatchInvitationsResponse {
  event_name: string
  event_code: string
  starts_at: string | null
  venue_label: string | null
  design: InvitationDesign
  cards: PrintableGuestCard[]
}

export interface CheckInItem {
  id: string
  guest_id: string
  full_name: string
  institution: string | null
  category: string
  invitation_code: string
  seat_label: string | null
  method: string
  checked_in_at: string
  checked_in_by_name: string | null
}

export interface CategoryCount {
  category: string
  total: number
  checked_in: number
}

export interface CheckInOverview {
  event_id: string
  total_guests: number
  checked_in_count: number
  by_category: CategoryCount[]
  recent: CheckInItem[]
}

export interface CheckInResult {
  status: 'checked_in' | 'already_checked_in'
  message: string
  guest: CheckInItem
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

export const activeRequests = ref(0)
export const isNetworkLoading = computed(() => activeRequests.value > 0)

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

  activeRequests.value += 1
  try {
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

    if (res.status === 204) {
      return undefined as T
    }

    return (await res.json()) as T
  } finally {
    activeRequests.value = Math.max(0, activeRequests.value - 1)
  }
}
