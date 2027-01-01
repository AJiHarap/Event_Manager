<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { apiFetch, type HotelWithRooms, type RoomDetail } from '../api/client'

const hotels = ref<HotelWithRooms[]>([])
const loading = ref(false)
const saving = ref(false)
const error = ref('')
const message = ref('')

const hotelForm = ref({
  name: '',
  address: '',
  city: 'Bengkulu',
})

const roomForms = ref<Record<string, { name: string; length_m: string; width_m: string; notes: string; is_verified: boolean }>>({})

function getRoomForm(hotelId: string) {
  if (!roomForms.value[hotelId]) {
    roomForms.value[hotelId] = { name: '', length_m: '', width_m: '', notes: '', is_verified: false }
  }
  return roomForms.value[hotelId]
}

async function loadHotels() {
  loading.value = true
  error.value = ''
  try {
    hotels.value = await apiFetch<HotelWithRooms[]>('/hotels')
    for (const h of hotels.value) getRoomForm(h.id)
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal memuat daftar venue'
  } finally {
    loading.value = false
  }
}

async function addHotel() {
  saving.value = true
  error.value = ''
  message.value = ''
  try {
    await apiFetch('/hotels', {
      method: 'POST',
      body: JSON.stringify({
        name: hotelForm.value.name,
        address: hotelForm.value.address || null,
        city: hotelForm.value.city || 'Bengkulu',
      }),
    })
    hotelForm.value = { name: '', address: '', city: 'Bengkulu' }
    message.value = 'Hotel/venue berhasil ditambahkan.'
    await loadHotels()
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal menambah hotel'
  } finally {
    saving.value = false
  }
}

async function removeHotel(id: string, name: string) {
  if (!confirm(`Hapus hotel "${name}"?`)) return
  error.value = ''
  message.value = ''
  try {
    await apiFetch(`/hotels/${id}`, { method: 'DELETE' })
    message.value = `Hotel "${name}" dihapus.`
    await loadHotels()
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal menghapus hotel'
  }
}

async function addRoom(hotelId: string) {
  const f = getRoomForm(hotelId)
  if (!f.name.trim()) return
  saving.value = true
  error.value = ''
  message.value = ''
  try {
    await apiFetch(`/hotels/${hotelId}/rooms`, {
      method: 'POST',
      body: JSON.stringify({
        name: f.name,
        length_m: f.length_m ? Number(f.length_m) : null,
        width_m: f.width_m ? Number(f.width_m) : null,
        is_verified: f.is_verified,
        notes: f.notes || null,
      }),
    })
    roomForms.value[hotelId] = { name: '', length_m: '', width_m: '', notes: '', is_verified: false }
    message.value = 'Ruangan berhasil ditambahkan.'
    await loadHotels()
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal menambah ruangan'
  } finally {
    saving.value = false
  }
}

async function toggleVerify(room: RoomDetail) {
  error.value = ''
  message.value = ''
  try {
    await apiFetch(`/rooms/${room.id}`, {
      method: 'PATCH',
      body: JSON.stringify({ is_verified: !room.is_verified }),
    })
    message.value = `Status ruangan "${room.name}" diperbarui.`
    await loadHotels()
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal memperbarui status ruangan'
  }
}

async function removeRoom(room: RoomDetail) {
  if (!confirm(`Hapus ruangan "${room.name}"?`)) return
  error.value = ''
  message.value = ''
  try {
    await apiFetch(`/rooms/${room.id}`, { method: 'DELETE' })
    message.value = `Ruangan "${room.name}" dihapus.`
    await loadHotels()
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal menghapus ruangan'
  }
}

onMounted(loadHotels)
</script>

<template>
  <div>
    <div class="card" style="margin-bottom: 1rem;">
      <h1>Kelola Venue &amp; Ruangan</h1>
      <p class="subtitle">
        Khusus <strong>Super Admin</strong>. Ukuran ruangan yang akurat dipakai untuk skala denah kursi.
      </p>

      <div v-if="error" class="alert alert-error">{{ error }}</div>
      <div v-if="message" class="alert alert-ok">{{ message }}</div>

      <form @submit.prevent="addHotel">
        <div class="form-grid">
          <div class="field">
            <label for="hotel-name">Nama Hotel / Gedung</label>
            <input id="hotel-name" v-model="hotelForm.name" type="text" required placeholder="Contoh: Mercure Bengkulu" />
          </div>
          <div class="field">
            <label for="hotel-city">Kota</label>
            <input id="hotel-city" v-model="hotelForm.city" type="text" placeholder="Bengkulu" />
          </div>
          <div class="field">
            <label for="hotel-addr">Alamat (opsional)</label>
            <input id="hotel-addr" v-model="hotelForm.address" type="text" placeholder="Jl. ..." />
          </div>
        </div>
        <button type="submit" class="btn" :disabled="saving">
          <span v-if="saving" class="spinner spinner-sm spinner-light"></span>
          <span>Tambah Hotel / Venue</span>
        </button>
      </form>
    </div>

    <div v-if="loading" class="loading-banner" style="margin-bottom: 1rem;">
      <span class="spinner"></span>
      <span>Memuat daftar hotel &amp; ruangan...</span>
    </div>

    <div v-for="hotel in hotels" :key="hotel.id" class="card" style="margin-bottom: 1rem;">
      <div style="display: flex; justify-content: space-between; align-items: start; gap: 1rem; flex-wrap: wrap;">
        <div>
          <h2 style="margin-bottom: 0.25rem;">{{ hotel.name }}</h2>
          <p style="margin: 0; font-size: 0.88rem; color: var(--muted);">
            {{ hotel.city }}<span v-if="hotel.address"> · {{ hotel.address }}</span>
          </p>
        </div>
        <button type="button" class="btn btn-danger btn-sm" @click="removeHotel(hotel.id, hotel.name)">
          Hapus Hotel
        </button>
      </div>

      <div class="table-wrap" style="margin-top: 1rem;">
        <table>
          <thead>
            <tr>
              <th>Ruangan</th>
              <th>Ukuran (P×L)</th>
              <th>Luas</th>
              <th>Status</th>
              <th>Catatan</th>
              <th>Aksi</th>
            </tr>
          </thead>
          <tbody>
            <tr v-if="!hotel.rooms.length">
              <td colspan="6" style="color: var(--muted);">Belum ada ruangan terdaftar.</td>
            </tr>
            <tr v-for="room in hotel.rooms" :key="room.id">
              <td><strong>{{ room.name }}</strong></td>
              <td>
                <span v-if="room.length_m && room.width_m">{{ room.length_m }}×{{ room.width_m }} m</span>
                <span v-else style="color: var(--muted);">Belum diisi</span>
              </td>
              <td>
                <span v-if="room.area_m2">{{ room.area_m2 }} m²</span>
                <span v-else style="color: var(--muted);">-</span>
              </td>
              <td>
                <span :class="room.is_verified ? 'badge badge-ok' : 'badge badge-warn'">
                  {{ room.is_verified ? 'Terverifikasi' : 'Unverified' }}
                </span>
              </td>
              <td style="font-size: 0.84rem; color: var(--muted);">{{ room.notes || '-' }}</td>
              <td>
                <div class="row-actions">
                  <button type="button" class="btn btn-secondary btn-sm" @click="toggleVerify(room)">
                    {{ room.is_verified ? 'Batalkan Verifikasi' : 'Verifikasi' }}
                  </button>
                  <button type="button" class="btn btn-danger btn-sm" @click="removeRoom(room)">
                    Hapus
                  </button>
                </div>
              </td>
            </tr>
          </tbody>
        </table>
      </div>

      <form style="margin-top: 1rem; padding-top: 1rem; border-top: 1px solid var(--border);" @submit.prevent="addRoom(hotel.id)">
        <div class="form-grid">
          <div class="field">
            <label>Nama Ruangan Baru</label>
            <input v-model="getRoomForm(hotel.id).name" type="text" placeholder="Ballroom A" required />
          </div>
          <div class="field">
            <label>Panjang (m)</label>
            <input v-model="getRoomForm(hotel.id).length_m" type="number" step="0.1" min="1" placeholder="24" />
          </div>
          <div class="field">
            <label>Lebar (m)</label>
            <input v-model="getRoomForm(hotel.id).width_m" type="number" step="0.1" min="1" placeholder="16" />
          </div>
          <div class="field">
            <label>Catatan</label>
            <input v-model="getRoomForm(hotel.id).notes" type="text" placeholder="Lokasi pintu / pilar" />
          </div>
        </div>
        <div style="display: flex; align-items: center; gap: 1rem; flex-wrap: wrap;">
          <label style="display: inline-flex; align-items: center; gap: 0.4rem; font-size: 0.88rem;">
            <input v-model="getRoomForm(hotel.id).is_verified" type="checkbox" />
            Sudah terverifikasi lapangan
          </label>
          <button type="submit" class="btn btn-sm" :disabled="saving">Tambah Ruangan</button>
        </div>
      </form>
    </div>
  </div>
</template>
