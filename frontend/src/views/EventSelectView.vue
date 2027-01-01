<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { apiFetch, type EventItem, type RoomOption } from '../api/client'
import { useAuthStore } from '../stores/auth'

const auth = useAuthStore()
const router = useRouter()

const events = ref<EventItem[]>([])
const rooms = ref<RoomOption[]>([])
const eventCodeInput = ref('')
const loading = ref(false)
const error = ref('')
const message = ref('')

const canManageEvents = () => auth.user?.role === 'super_admin' || auth.user?.role === 'admin'

const form = ref({
  name: '',
  event_code: '',
  room_id: '',
  description: '',
  starts_at: '',
  retention_delete_at: '',
})

async function loadData() {
  loading.value = true
  error.value = ''
  try {
    const [e, r] = await Promise.all([
      apiFetch<EventItem[]>('/events'),
      apiFetch<RoomOption[]>('/rooms'),
    ])
    events.value = e
    rooms.value = r
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal memuat daftar event'
  } finally {
    loading.value = false
  }
}

async function openByCode() {
  error.value = ''
  const code = eventCodeInput.value.trim().toUpperCase()
  if (!code) return
  try {
    const ev = await apiFetch<EventItem>('/events/lookup', {
      method: 'POST',
      body: JSON.stringify({ event_code: code }),
    })
    await router.push(`/events/${ev.id}/guests`)
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Event tidak ditemukan'
  }
}

async function createEvent() {
  error.value = ''
  message.value = ''
  try {
    const payload = {
      name: form.value.name,
      event_code: form.value.event_code.trim() || null,
      room_id: form.value.room_id || null,
      description: form.value.description.trim() || null,
      starts_at: form.value.starts_at ? new Date(form.value.starts_at).toISOString() : null,
      retention_delete_at: form.value.retention_delete_at
        ? new Date(form.value.retention_delete_at).toISOString()
        : null,
    }
    const ev = await apiFetch<EventItem>('/events', {
      method: 'POST',
      body: JSON.stringify(payload),
    })
    message.value = `Event "${ev.name}" dibuat dengan kode ${ev.event_code}.`
    form.value = { name: '', event_code: '', room_id: '', description: '', starts_at: '', retention_delete_at: '' }
    await loadData()
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal membuat event'
  }
}

async function duplicateEvent(id: string) {
  error.value = ''
  message.value = ''
  try {
    const ev = await apiFetch<EventItem>(`/events/${id}/duplicate`, { method: 'POST' })
    message.value = `Event diduplikasi dengan kode baru ${ev.event_code}.`
    await loadData()
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal menduplikasi event'
  }
}

async function archiveEvent(id: string) {
  error.value = ''
  message.value = ''
  try {
    await apiFetch<EventItem>(`/events/${id}/archive`, { method: 'POST' })
    message.value = 'Event berhasil diarsipkan.'
    await loadData()
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal mengarsipkan event'
  }
}

function statusBadge(status: EventItem['status']) {
  if (status === 'active') return { cls: 'badge badge-ok', label: 'Aktif' }
  if (status === 'archived') return { cls: 'badge badge-danger', label: 'Arsip' }
  return { cls: 'badge badge-warn', label: 'Draf' }
}

function roomLabel(r: RoomOption) {
  const size = r.length_m && r.width_m ? `${r.length_m}×${r.width_m} m` : 'ukuran belum diisi'
  const ver = r.is_verified ? 'terverifikasi' : 'unverified'
  return `${r.hotel_name} — ${r.room_name} (${size}, ${ver})`
}

onMounted(loadData)
</script>

<template>
  <div>
    <div class="card" style="margin-bottom: 1rem;">
      <h1>Pilih atau Cari Event</h1>
      <p class="subtitle">Masukkan kode event untuk membuka event yang ditugaskan kepada Anda</p>

      <div v-if="error" class="alert alert-error">{{ error }}</div>
      <div v-if="message" class="alert alert-ok">{{ message }}</div>

      <form
        style="display: flex; gap: 0.65rem; flex-wrap: wrap; align-items: end;"
        @submit.prevent="openByCode"
      >
        <div style="flex: 1; min-width: 220px;">
          <label for="event-code-lookup" style="font-size: 0.84rem; font-weight: 600;">Kode Event</label>
          <input
            id="event-code-lookup"
            v-model="eventCodeInput"
            type="text"
            placeholder="Contoh: MT-8K4P2X"
            required
          />
        </div>
        <button type="submit" class="btn">Buka Event</button>
      </form>
    </div>

    <div v-if="canManageEvents()" class="card" style="margin-bottom: 1rem;">
      <h2>Buat Event Baru</h2>
      <form @submit.prevent="createEvent">
        <div class="form-grid">
          <div class="field">
            <label for="ev-name">Nama Event</label>
            <input id="ev-name" v-model="form.name" type="text" required placeholder="Gala Dinner Bank Bengkulu" />
          </div>
          <div class="field">
            <label for="ev-code">Kode Event (opsional)</label>
            <input id="ev-code" v-model="form.event_code" type="text" placeholder="Otomatis jika kosong" />
          </div>
          <div class="field">
            <label for="ev-room">Ruangan Hotel</label>
            <select id="ev-room" v-model="form.room_id">
              <option value="">-- Pilih nanti --</option>
              <option v-for="r in rooms" :key="r.id" :value="r.id">{{ roomLabel(r) }}</option>
            </select>
          </div>
          <div class="field">
            <label for="ev-start">Tanggal Mulai</label>
            <input id="ev-start" v-model="form.starts_at" type="datetime-local" />
          </div>
          <div class="field">
            <label for="ev-ret">Hapus Data Tamu Setelah</label>
            <input id="ev-ret" v-model="form.retention_delete_at" type="datetime-local" />
          </div>
        </div>
        <p style="font-size: 0.8rem; color: var(--muted); margin-top: -0.25rem;">
          Catatan: Nama hotel dan ukuran ruangan hanya dapat ditambah atau diubah oleh <strong>Super Admin</strong>.
        </p>
        <button type="submit" class="btn">Simpan Event</button>
      </form>
    </div>

    <div class="card">
      <h2>Daftar Event Anda</h2>
      <p v-if="!loading && events.length === 0" style="color: var(--muted); margin-bottom: 0;">
        Belum ada event yang ditugaskan.
      </p>
      <div v-else class="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Kode</th>
              <th>Nama Event</th>
              <th>Venue</th>
              <th>Tamu</th>
              <th>Status</th>
              <th>Aksi</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="ev in events" :key="ev.id">
              <td class="mono">{{ ev.event_code }}</td>
              <td>{{ ev.name }}</td>
              <td>{{ ev.hotel_name ? `${ev.hotel_name} — ${ev.room_name}` : '-' }}</td>
              <td>{{ ev.guest_count }}</td>
              <td><span :class="statusBadge(ev.status).cls">{{ statusBadge(ev.status).label }}</span></td>
              <td>
                <div class="row-actions">
                  <RouterLink :to="`/events/${ev.id}/guests`" class="btn btn-sm">Tamu</RouterLink>
                  <button
                    v-if="canManageEvents()"
                    type="button"
                    class="btn btn-secondary btn-sm"
                    @click="duplicateEvent(ev.id)"
                  >
                    Duplikasi
                  </button>
                  <button
                    v-if="canManageEvents() && ev.status !== 'archived'"
                    type="button"
                    class="btn btn-danger btn-sm"
                    @click="archiveEvent(ev.id)"
                  >
                    Arsipkan
                  </button>
                </div>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>
  </div>
</template>
