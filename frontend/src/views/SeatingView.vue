<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import {
  apiFetch,
  type SeatInfo,
  type SeatingOverview,
  type TableWithSeats,
} from '../api/client'
import EventTabs from '../components/EventTabs.vue'
import { useAuthStore } from '../stores/auth'

const route = useRoute()
const auth = useAuthStore()
const eventId = computed(() => String(route.params.eventId || ''))
const canManage = computed(() => auth.user?.role === 'super_admin' || auth.user?.role === 'admin')

const data = ref<SeatingOverview | null>(null)
const loading = ref(false)
const busy = ref(false)
const error = ref('')
const message = ref('')

const selectedTableId = ref<string | null>(null)
const selectedSeat = ref<SeatInfo | null>(null)
const guestToAssign = ref('')
const allowNonVipOnVipTable = ref(false)
const templateName = ref('')

const newTable = ref({
  label: '',
  shape: 'round' as 'round' | 'rect' | 'u_shape' | 'row',
  is_vip: false,
  seat_count: 8,
})

// Drag state on the SVG floor plan
const canvasRef = ref<HTMLElement | null>(null)
const dragState = ref<{
  tableId: string
  startClientX: number
  startClientY: number
  startX: number
  startY: number
} | null>(null)

const selectedTable = computed(() =>
  data.value?.tables.find((t) => t.id === selectedTableId.value) || null,
)

const selectableUnassignedGuests = computed(() => {
  const list = data.value?.unassigned_guests || []
  if (selectedTable.value?.is_vip && !allowNonVipOnVipTable.value) {
    return list.filter((g) => g.category === 'vvip' || g.category === 'vip')
  }
  return list
})

const fillPercent = computed(() => {
  if (!data.value || data.value.total_seats === 0) return 0
  return Math.round((data.value.occupied_seats / data.value.total_seats) * 100)
})

const scalePxPerMeter = computed(() => {
  const len = data.value?.room_length_m || 24
  return Math.max(18, Math.min(36, 760 / len))
})

const boardStyle = computed(() => {
  const len = data.value?.room_length_m || 24
  const wid = data.value?.room_width_m || 16
  const s = scalePxPerMeter.value
  return {
    width: `${len * s}px`,
    height: `${wid * s}px`,
    backgroundSize: `${s}px ${s}px`,
  }
})

const snapToGrid = ref(true)
const gridStepM = ref(0.5)

function snapVal(v: number): number {
  if (!snapToGrid.value) return Number(v.toFixed(2))
  const step = gridStepM.value
  return Number((Math.round(v / step) * step).toFixed(2))
}

const roomGridEstimate = computed(() => {
  if (!data.value) return null
  const len = data.value.room_length_m
  const wid = data.value.room_width_m
  const stageReserve = 3.5
  const usableW = Math.max(0, len - 2)
  const usableH = Math.max(0, wid - stageReserve - 1)
  const isRound = newTable.value.shape === 'round'
  const cellW = (isRound ? 1.8 : 2.4) + 1.4
  const cellH = (isRound ? 1.8 : 1.1) + 1.4
  const cols = Math.max(0, Math.floor(usableW / cellW))
  const rows = Math.max(0, Math.floor(usableH / cellH))
  return {
    len,
    wid,
    cols,
    rows,
    maxTables: cols * rows,
  }
})

function tableStyle(t: TableWithSeats) {
  const s = scalePxPerMeter.value
  if (t.shape === 'round') {
    const size = Math.max(58, Math.max(t.width_m, t.height_m) * s)
    return {
      left: `${t.x_m * s}px`,
      top: `${t.y_m * s}px`,
      width: `${size}px`,
      height: `${size}px`,
      borderRadius: '50%',
      transform: `rotate(${t.rotation_deg}deg)`,
    }
  }
  return {
    left: `${t.x_m * s}px`,
    top: `${t.y_m * s}px`,
    width: `${Math.max(58, t.width_m * s)}px`,
    height: `${Math.max(44, t.height_m * s)}px`,
    borderRadius: '8px',
    transform: `rotate(${t.rotation_deg}deg)`,
  }
}

function overlapsAny(x: number, y: number, w: number, h: number, ignoreId?: string): boolean {
  if (!data.value) return false
  const pad = 0.25
  for (const other of data.value.tables) {
    if (other.id === ignoreId) continue
    const ow = other.shape === 'round' ? Math.max(other.width_m, other.height_m) : other.width_m
    const oh = other.shape === 'round' ? Math.max(other.width_m, other.height_m) : other.height_m
    if (
      x < other.x_m + ow + pad &&
      x + w + pad > other.x_m &&
      y < other.y_m + oh + pad &&
      y + h + pad > other.y_m
    ) {
      return true
    }
  }
  return false
}

async function loadSeating() {
  loading.value = true
  error.value = ''
  try {
    data.value = await apiFetch<SeatingOverview>(`/events/${eventId.value}/seating`)
    if (selectedTableId.value && !data.value.tables.some((t) => t.id === selectedTableId.value)) {
      selectedTableId.value = null
      selectedSeat.value = null
    }
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal memuat denah tempat duduk'
  } finally {
    loading.value = false
  }
}

async function addTable() {
  if (!newTable.value.label.trim()) return
  busy.value = true
  error.value = ''
  message.value = ''
  try {
    const maxW = data.value?.room_length_m || 24
    const maxH = data.value?.room_width_m || 16
    const tw = newTable.value.shape === 'round' ? 1.8 : 2.4
    const th = newTable.value.shape === 'round' ? 1.8 : 1.1
    let spawnX = 1.5
    let spawnY = 4.0
    let found = false
    for (let y = 4.0; y <= maxH - th - 0.5 && !found; y += 3.0) {
      for (let x = 1.5; x <= maxW - tw - 0.5 && !found; x += 3.2) {
        if (!overlapsAny(x, y, tw, th)) {
          spawnX = Number(x.toFixed(2))
          spawnY = Number(y.toFixed(2))
          found = true
        }
      }
    }
    const created = await apiFetch<TableWithSeats>(`/events/${eventId.value}/tables`, {
      method: 'POST',
      body: JSON.stringify({
        label: newTable.value.label.trim(),
        shape: newTable.value.shape,
        is_vip: newTable.value.is_vip,
        seat_count: Number(newTable.value.seat_count) || 8,
        x_m: spawnX,
        y_m: spawnY,
      }),
    })
    newTable.value = { label: '', shape: newTable.value.shape, is_vip: false, seat_count: 8 }
    if (data.value) {
      data.value.tables.push(created)
      data.value.total_seats += created.seat_count
    }
    message.value = `Meja "${created.label}" ditambahkan.`
    selectedTableId.value = created.id
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal menambah meja'
  } finally {
    busy.value = false
  }
}

function startDrag(e: PointerEvent, t: TableWithSeats) {
  selectedTableId.value = t.id
  if (!canManage.value) return
  e.preventDefault()
  dragState.value = {
    tableId: t.id,
    startClientX: e.clientX,
    startClientY: e.clientY,
    startX: t.x_m,
    startY: t.y_m,
  }
  window.addEventListener('pointermove', onDragMove)
  window.addEventListener('pointerup', onDragEnd)
}

function onDragMove(e: PointerEvent) {
  if (!dragState.value || !data.value) return
  const t = data.value.tables.find((x) => x.id === dragState.value?.tableId)
  if (!t) return
  const dx = (e.clientX - dragState.value.startClientX) / scalePxPerMeter.value
  const dy = (e.clientY - dragState.value.startClientY) / scalePxPerMeter.value
  const tw = t.shape === 'round' ? Math.max(t.width_m, t.height_m) : t.width_m
  const th = t.shape === 'round' ? Math.max(t.width_m, t.height_m) : t.height_m
  const nextX = Math.max(0, Math.min(data.value.room_length_m - tw, snapVal(dragState.value.startX + dx)))
  const nextY = Math.max(0, Math.min(data.value.room_width_m - th, snapVal(dragState.value.startY + dy)))

  if (!overlapsAny(nextX, nextY, tw, th, t.id)) {
    t.x_m = nextX
    t.y_m = nextY
  } else if (!overlapsAny(nextX, t.y_m, tw, th, t.id)) {
    t.x_m = nextX
  } else if (!overlapsAny(t.x_m, nextY, tw, th, t.id)) {
    t.y_m = nextY
  }
}

async function arrangeTablesToGrid() {
  if (!data.value || !data.value.tables.length) return
  busy.value = true
  error.value = ''
  message.value = ''
  const maxW = data.value.room_length_m
  let x = 1.5
  let y = 4.0
  let rowMaxH = 0
  const gap = 1.0
  const updates: Array<Promise<unknown>> = []

  const sorted = [...data.value.tables].sort((a, b) => {
    if (a.is_vip !== b.is_vip) return a.is_vip ? -1 : 1
    return a.label.localeCompare(b.label)
  })

  for (const t of sorted) {
    const tw = t.shape === 'round' ? Math.max(t.width_m, t.height_m) : t.width_m
    const th = t.shape === 'round' ? Math.max(t.width_m, t.height_m) : t.height_m
    if (x + tw + 1.0 > maxW && x > 1.5) {
      x = 1.5
      y = Number((y + rowMaxH + gap).toFixed(2))
      rowMaxH = 0
    }
    t.x_m = snapVal(x)
    t.y_m = snapVal(y)
    updates.push(
      apiFetch(`/events/${eventId.value}/tables/${t.id}`, {
        method: 'PATCH',
        body: JSON.stringify({ x_m: t.x_m, y_m: t.y_m }),
      }),
    )
    x += tw + gap
    rowMaxH = Math.max(rowMaxH, th)
  }

  try {
    await Promise.all(updates)
    message.value = `${sorted.length} meja berhasil dirapikan ke grid (VIP di baris depan).`
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Sebagian posisi meja gagal disimpan'
  } finally {
    busy.value = false
  }
}

async function onDragEnd() {
  window.removeEventListener('pointermove', onDragMove)
  window.removeEventListener('pointerup', onDragEnd)
  if (!dragState.value || !data.value) return
  const t = data.value.tables.find((x) => x.id === dragState.value?.tableId)
  dragState.value = null
  if (!t) return
  try {
    await apiFetch(`/events/${eventId.value}/tables/${t.id}`, {
      method: 'PATCH',
      body: JSON.stringify({ x_m: t.x_m, y_m: t.y_m }),
    })
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal menyimpan posisi meja'
  }
}

async function removeTable(t: TableWithSeats) {
  if (!confirm(`Hapus meja "${t.label}" beserta ${t.seat_count} kursinya?`)) return
  busy.value = true
  error.value = ''
  message.value = ''
  try {
    await apiFetch(`/events/${eventId.value}/tables/${t.id}`, { method: 'DELETE' })
    if (data.value) {
      let freed = 0
      for (const s of t.seats) {
        if (s.guest_id && s.guest_name) {
          freed += 1
          data.value.unassigned_guests.push({
            id: s.guest_id,
            full_name: s.guest_name,
            institution: s.guest_institution,
            category: s.guest_category || 'regular',
            invitation_code: '',
          })
        }
      }
      data.value.tables = data.value.tables.filter((x) => x.id !== t.id)
      data.value.total_seats = Math.max(0, data.value.total_seats - t.seat_count)
      data.value.occupied_seats = Math.max(0, data.value.occupied_seats - freed)
    }
    message.value = `Meja "${t.label}" dihapus.`
    selectedTableId.value = null
    selectedSeat.value = null
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal menghapus meja'
  } finally {
    busy.value = false
  }
}

async function assignSelectedSeat(guestId: string | null) {
  if (!selectedSeat.value || !data.value) return
  const seat = selectedSeat.value
  const prevSeat = { ...seat }
  const prevOccupied = data.value.occupied_seats
  const prevUnassigned = [...data.value.unassigned_guests]

  // Apply optimistic local update for instant responsiveness
  if (prevSeat.guest_id && prevSeat.guest_name) {
    data.value.unassigned_guests.push({
      id: prevSeat.guest_id,
      full_name: prevSeat.guest_name,
      institution: prevSeat.guest_institution,
      category: prevSeat.guest_category || 'regular',
      invitation_code: '',
    })
    data.value.occupied_seats = Math.max(0, data.value.occupied_seats - 1)
  }

  if (guestId) {
    const idx = data.value.unassigned_guests.findIndex((g) => g.id === guestId)
    if (idx !== -1) {
      const g = data.value.unassigned_guests.splice(idx, 1)[0]
      seat.guest_id = g.id
      seat.guest_name = g.full_name
      seat.guest_category = g.category
      seat.guest_institution = g.institution
      data.value.occupied_seats += 1
    }
  } else {
    seat.guest_id = null
    seat.guest_name = null
    seat.guest_category = null
    seat.guest_institution = null
  }

  const pendingSeatId = seat.id
  guestToAssign.value = ''
  busy.value = true
  error.value = ''
  message.value = ''

  try {
    await apiFetch(`/events/${eventId.value}/seats/assign`, {
      method: 'POST',
      body: JSON.stringify({ seat_id: pendingSeatId, guest_id: guestId }),
    })
    message.value = guestId ? 'Kursi berhasil diisi.' : 'Kursi dikosongkan.'
  } catch (err) {
    // Roll back on failure
    Object.assign(seat, prevSeat)
    if (data.value) {
      data.value.occupied_seats = prevOccupied
      data.value.unassigned_guests = prevUnassigned
    }
    error.value = err instanceof Error ? err.message : 'Gagal menetapkan kursi'
  } finally {
    busy.value = false
  }
}

async function runAutoAssign() {
  busy.value = true
  error.value = ''
  message.value = ''
  try {
    const res = await apiFetch<{ assigned_count: number }>(
      `/events/${eventId.value}/seats/auto-assign`,
      { method: 'POST' },
    )
    message.value = `Auto-assign selesai: ${res.assigned_count} tamu ditempatkan (VIP diprioritaskan ke meja VIP).`
    await loadSeating()
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal auto-assign kursi'
  } finally {
    busy.value = false
  }
}

async function saveTemplate() {
  if (!templateName.value.trim()) return
  busy.value = true
  error.value = ''
  message.value = ''
  try {
    await apiFetch(`/events/${eventId.value}/save-template`, {
      method: 'POST',
      body: JSON.stringify({ name: templateName.value.trim() }),
    })
    message.value = `Template denah "${templateName.value}" berhasil disimpan.`
    templateName.value = ''
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal menyimpan template'
  } finally {
    busy.value = false
  }
}

function occupiedCount(t: TableWithSeats) {
  return t.seats.filter((s) => s.guest_id).length
}

onMounted(loadSeating)
</script>

<template>
  <div>
    <EventTabs :event-id="eventId" />

    <div class="card" style="margin-bottom: 1rem;">
      <div style="display: flex; justify-content: space-between; align-items: start; gap: 1rem; flex-wrap: wrap;">
        <div>
          <h1>Denah &amp; Kursi{{ data ? ` — ${data.event_name}` : '' }}</h1>
          <p class="subtitle" style="margin-bottom: 0.5rem;">
            <span v-if="data?.hotel_name || data?.room_name">
              {{ data.hotel_name }} — {{ data.room_name }}
              ({{ data.room_length_m }}×{{ data.room_width_m }} m)
            </span>
            <span v-else>Ukuran kanvas standar 24×16 m</span>
          </p>
        </div>
        <div v-if="canManage" style="display: flex; gap: 0.5rem; flex-wrap: wrap;">
          <button type="button" class="btn btn-accent btn-sm" :disabled="busy" @click="runAutoAssign">
            <span v-if="busy" class="spinner spinner-sm spinner-light"></span>
            <span>Auto-Assign Tamu</span>
          </button>
          <button type="button" class="btn btn-secondary btn-sm" :disabled="loading" @click="loadSeating">
            Muat Ulang
          </button>
        </div>
      </div>

      <div v-if="error" class="alert alert-error" style="margin-top: 0.75rem;">{{ error }}</div>
      <div v-if="message" class="alert alert-ok" style="margin-top: 0.75rem;">{{ message }}</div>

      <div v-if="data" style="margin-top: 0.85rem;">
        <div style="display: flex; justify-content: space-between; font-size: 0.86rem; margin-bottom: 0.3rem;">
          <span>Keterisian Kursi: <strong>{{ data.occupied_seats }} / {{ data.total_seats }}</strong></span>
          <span>Belum dapat kursi: <strong>{{ data.unassigned_guests.length }}</strong> tamu</span>
        </div>
        <div class="progress-track">
          <div class="progress-fill" :style="{ width: `${fillPercent}%` }"></div>
        </div>
      </div>
    </div>

    <div v-if="loading && !data" class="loading-banner" style="margin-bottom: 1rem;">
      <span class="spinner"></span>
      <span>Memuat denah meja &amp; kursi...</span>
    </div>

    <div v-if="canManage" class="card" style="margin-bottom: 1rem;">
      <h3>Tambah Meja</h3>
      <form class="form-grid" @submit.prevent="addTable">
        <div class="field" style="margin-bottom: 0;">
          <label>Label Meja</label>
          <input v-model="newTable.label" type="text" placeholder="Contoh: VIP-1 atau A1" required />
        </div>
        <div class="field" style="margin-bottom: 0;">
          <label>Bentuk</label>
          <select v-model="newTable.shape">
            <option value="round">Bundar</option>
            <option value="rect">Persegi Panjang</option>
            <option value="u_shape">Huruf U</option>
            <option value="row">Deret Kursi</option>
          </select>
        </div>
        <div class="field" style="margin-bottom: 0;">
          <label>Jumlah Kursi</label>
          <input v-model.number="newTable.seat_count" type="number" min="1" max="200" required />
        </div>
        <div style="display: flex; align-items: end; gap: 0.75rem; flex-wrap: wrap;">
          <label style="display: inline-flex; align-items: center; gap: 0.4rem; font-size: 0.88rem; min-height: 40px;">
            <input v-model="newTable.is_vip" type="checkbox" />
            Meja VIP
          </label>
          <button type="submit" class="btn" :disabled="busy">Tambah</button>
        </div>
      </form>
    </div>

    <div v-if="data" style="display: grid; grid-template-columns: minmax(0, 1fr) 320px; gap: 1rem; align-items: start;">
      <!-- Interactive Floor Plan -->
      <div class="card" style="overflow-x: auto;">
        <div style="display: flex; justify-content: space-between; align-items: center; margin-bottom: 0.75rem; flex-wrap: wrap; gap: 0.5rem;">
          <div style="font-size: 0.84rem; color: var(--muted); display: flex; align-items: center; gap: 0.75rem; flex-wrap: wrap;">
            <span>1 kotak = <strong>1×1 m</strong></span>
            <span v-if="roomGridEstimate">
              · Kapasitas grid: ~<strong>{{ roomGridEstimate.maxTables }} meja</strong> ({{ roomGridEstimate.cols }}×{{ roomGridEstimate.rows }})
            </span>
            <label v-if="canManage" style="display: inline-flex; align-items: center; gap: 0.35rem; color: var(--text);">
              <input v-model="snapToGrid" type="checkbox" />
              Snap grid
            </label>
            <select v-if="canManage && snapToGrid" v-model.number="gridStepM" style="width: auto; padding: 0.2rem 0.45rem; font-size: 0.8rem;">
              <option :value="0.5">0.5 m</option>
              <option :value="1">1 m</option>
            </select>
          </div>
          <div style="display: flex; gap: 0.45rem; align-items: center; flex-wrap: wrap;">
            <button
              v-if="canManage && data.tables.length"
              type="button"
              class="btn btn-secondary btn-sm"
              :disabled="busy"
              @click="arrangeTablesToGrid"
            >
              Rapikan ke Grid
            </button>
            <span class="badge badge-warn">VIP</span>
            <span class="badge badge-primary">Reguler</span>
          </div>
        </div>

        <div ref="canvasRef" class="floor-canvas" :style="boardStyle">
          <div class="stage-box">PANGGUNG / STAGE</div>

          <button
            v-for="t in data.tables"
            :key="t.id"
            type="button"
            class="table-node"
            :class="{
              'table-vip': t.is_vip,
              'table-selected': selectedTableId === t.id,
            }"
            :style="tableStyle(t)"
            @pointerdown="startDrag($event, t)"
            @click="selectedTableId = t.id; selectedSeat = null"
          >
            <strong>{{ t.label }}</strong>
            <span style="font-size: 0.72rem;">{{ occupiedCount(t) }}/{{ t.seat_count }}</span>
          </button>
        </div>

        <form
          v-if="canManage && data.room_id"
          style="display: flex; gap: 0.5rem; margin-top: 1rem; flex-wrap: wrap;"
          @submit.prevent="saveTemplate"
        >
          <input
            v-model="templateName"
            type="text"
            placeholder="Nama template denah ruangan..."
            style="flex: 1; min-width: 200px;"
          />
          <button type="submit" class="btn btn-secondary btn-sm" :disabled="busy || !templateName.trim()">
            Simpan Template
          </button>
        </form>
      </div>

      <!-- Seat Inspector Panel -->
      <div class="card">
        <template v-if="selectedTable">
          <div style="display: flex; justify-content: space-between; align-items: center; gap: 0.5rem;">
            <h3 style="margin-bottom: 0;">Meja {{ selectedTable.label }}</h3>
            <button v-if="canManage" type="button" class="btn btn-danger btn-sm" @click="removeTable(selectedTable)">
              Hapus
            </button>
          </div>
          <p style="font-size: 0.84rem; color: var(--muted); margin-top: 0.25rem;">
            {{ selectedTable.is_vip ? 'Kategori VIP' : 'Kategori Reguler' }} · {{ occupiedCount(selectedTable) }}/{{ selectedTable.seat_count }} terisi
          </p>

          <div style="display: flex; flex-direction: column; gap: 0.4rem; max-height: 300px; overflow-y: auto; margin-bottom: 1rem;">
            <button
              v-for="s in selectedTable.seats"
              :key="s.id"
              type="button"
              class="seat-row"
              :class="{ 'seat-row-active': selectedSeat?.id === s.id }"
              @click="selectedSeat = s; guestToAssign = s.guest_id || ''"
            >
              <span><strong>{{ s.label }}</strong></span>
              <span v-if="s.guest_name" style="font-size: 0.82rem; color: var(--primary);">{{ s.guest_name }}</span>
              <span v-else style="font-size: 0.8rem; color: var(--muted);">Kosong</span>
            </button>
          </div>

          <div v-if="selectedSeat && canManage" style="padding-top: 0.75rem; border-top: 1px solid var(--border);">
            <h4 style="margin: 0 0 0.4rem;">Atur Kursi {{ selectedSeat.label }}</h4>
            <label
              v-if="selectedTable.is_vip"
              style="display: inline-flex; align-items: center; gap: 0.4rem; font-size: 0.8rem; color: var(--muted); margin-bottom: 0.45rem;"
            >
              <input v-model="allowNonVipOnVipTable" type="checkbox" />
              Izinkan tamu non-VIP (override manual)
            </label>
            <select v-model="guestToAssign" style="margin-bottom: 0.5rem;">
              <option value="">
                {{
                  selectedTable.is_vip && !allowNonVipOnVipTable
                    ? '-- Pilih tamu VVIP/VIP --'
                    : '-- Pilih tamu belum dapat kursi --'
                }}
              </option>
              <option v-for="g in selectableUnassignedGuests" :key="g.id" :value="g.id">
                {{ g.full_name }} ({{ g.category.toUpperCase() }})
              </option>
            </select>
            <p
              v-if="selectedTable.is_vip && !allowNonVipOnVipTable && selectableUnassignedGuests.length === 0"
              style="font-size: 0.8rem; color: var(--warn); margin: -0.2rem 0 0.5rem;"
            >
              Tidak ada tamu VVIP/VIP yang belum mendapat kursi.
            </p>
            <div style="display: flex; gap: 0.4rem;">
              <button
                type="button"
                class="btn btn-sm"
                :disabled="busy || !guestToAssign"
                @click="assignSelectedSeat(guestToAssign)"
              >
                Tempatkan
              </button>
              <button
                v-if="selectedSeat.guest_id"
                type="button"
                class="btn btn-secondary btn-sm"
                :disabled="busy"
                @click="assignSelectedSeat(null)"
              >
                Kosongkan
              </button>
            </div>
          </div>
        </template>
        <template v-else>
          <h3>Detail Meja</h3>
          <p style="font-size: 0.88rem; color: var(--muted);">
            Pilih salah satu meja pada denah untuk melihat atau mengatur kursi tamu.
          </p>
        </template>
      </div>
    </div>
  </div>
</template>

<style scoped>
.floor-canvas {
  position: relative;
  background-color: #f8fafc;
  background-image:
    linear-gradient(to right, rgba(15, 58, 96, 0.08) 1px, transparent 1px),
    linear-gradient(to bottom, rgba(15, 58, 96, 0.08) 1px, transparent 1px);
  background-size: 28px 28px;
  border: 2px solid var(--primary);
  border-radius: 10px;
  overflow: hidden;
  touch-action: none;
}

.stage-box {
  position: absolute;
  top: 10px;
  left: 50%;
  transform: translateX(-50%);
  width: 44%;
  height: 44px;
  background: var(--primary);
  color: #ffffff;
  border-radius: 8px;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 0.82rem;
  font-weight: 700;
  letter-spacing: 0.06em;
}

.table-node {
  position: absolute;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  background: #dbeafe;
  color: #0f3a60;
  border: 2px solid #0f3a60;
  cursor: grab;
  font-size: 0.78rem;
  box-shadow: 0 2px 6px rgba(15, 58, 96, 0.14);
  transition: box-shadow 0.15s ease, transform 0.12s ease;
  user-select: none;
}

.table-node:active {
  cursor: grabbing;
}

.table-vip {
  background: #fef3c7;
  color: #92400e;
  border-color: #b45309;
}

.table-selected {
  box-shadow: 0 0 0 3px var(--accent), 0 6px 14px rgba(15, 58, 96, 0.22);
}

.seat-row {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 0.5rem;
  padding: 0.45rem 0.65rem;
  background: #f8fafc;
  border: 1px solid var(--border);
  border-radius: 7px;
  cursor: pointer;
  text-align: left;
}

.seat-row-active {
  border-color: var(--primary);
  background: #eff6ff;
}

@media (max-width: 860px) {
  div[style*="grid-template-columns"] {
    grid-template-columns: 1fr !important;
  }
}
</style>
