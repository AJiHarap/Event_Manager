<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import {
  apiFetch,
  type EventItem,
  type GuestItem,
  type ImportGuestResponse,
} from '../api/client'
import { useAuthStore } from '../stores/auth'
import EventTabs from '../components/EventTabs.vue'

const route = useRoute()
const auth = useAuthStore()
const eventId = computed(() => String(route.params.eventId || ''))
const canManage = computed(() => auth.user?.role === 'super_admin' || auth.user?.role === 'admin')

const eventInfo = ref<EventItem | null>(null)
const guests = ref<GuestItem[]>([])
const search = ref('')
const categoryFilter = ref('')
const sortBy = ref('full_name')
const sortDir = ref('asc')
const loading = ref(false)
const savingGuest = ref(false)
const error = ref('')
const message = ref('')

const form = ref({
  full_name: '',
  institution: '',
  category: 'regular',
  phone: '',
  notes: '',
})

const importFile = ref<File | null>(null)
const importResult = ref<ImportGuestResponse | null>(null)
const importing = ref(false)

async function loadAll() {
  loading.value = true
  error.value = ''
  try {
    const qs = new URLSearchParams({ sort: sortBy.value, dir: sortDir.value })
    if (search.value.trim()) qs.set('search', search.value.trim())
    if (categoryFilter.value) qs.set('category', categoryFilter.value)

    const [ev, list] = await Promise.all([
      apiFetch<EventItem>(`/events/${eventId.value}`),
      apiFetch<GuestItem[]>(`/events/${eventId.value}/guests?${qs.toString()}`),
    ])
    eventInfo.value = ev
    guests.value = list
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal memuat data tamu'
  } finally {
    loading.value = false
  }
}

async function addGuest() {
  error.value = ''
  message.value = ''
  savingGuest.value = true
  try {
    const created = await apiFetch<GuestItem>(`/events/${eventId.value}/guests`, {
      method: 'POST',
      body: JSON.stringify({
        full_name: form.value.full_name,
        institution: form.value.institution || null,
        category: form.value.category,
        phone: form.value.phone || null,
        notes: form.value.notes || null,
      }),
    })
    // Update list immediately without re-fetching event & full guest list
    const matchesCat = !categoryFilter.value || categoryFilter.value === created.category
    const q = search.value.trim().toLowerCase()
    const matchesSearch =
      !q ||
      created.full_name.toLowerCase().includes(q) ||
      (created.institution || '').toLowerCase().includes(q) ||
      created.invitation_code.toLowerCase().includes(q)
    if (matchesCat && matchesSearch) {
      guests.value = [created, ...guests.value]
    }
    message.value = `Tamu "${created.full_name}" berhasil ditambahkan.`
    form.value = { full_name: '', institution: '', category: form.value.category, phone: '', notes: '' }
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal menambah tamu'
  } finally {
    savingGuest.value = false
  }
}

async function removeGuest(id: string) {
  error.value = ''
  message.value = ''
  const previous = guests.value
  // Optimistic removal for instant feel
  guests.value = guests.value.filter((g) => g.id !== id)
  try {
    await apiFetch(`/events/${eventId.value}/guests/${id}`, { method: 'DELETE' })
    message.value = 'Tamu dihapus.'
  } catch (err) {
    guests.value = previous
    error.value = err instanceof Error ? err.message : 'Gagal menghapus tamu'
  }
}

function onFileChange(e: Event) {
  const input = e.target as HTMLInputElement
  importFile.value = input.files?.[0] || null
  importResult.value = null
}

async function runImport(dryRun: boolean) {
  if (!importFile.value) return
  error.value = ''
  message.value = ''
  importing.value = true
  try {
    const fd = new FormData()
    fd.append('file', importFile.value)
    const res = await apiFetch<ImportGuestResponse>(
      `/events/${eventId.value}/guests/import?dry_run=${dryRun ? 'true' : 'false'}`,
      { method: 'POST', body: fd },
    )
    importResult.value = res
    if (!dryRun) {
      message.value = `Import selesai: ${res.inserted} tamu berhasil disimpan.`
      await loadAll()
    }
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal memproses file import'
  } finally {
    importing.value = false
  }
}

function categoryBadge(cat: GuestItem['category']) {
  if (cat === 'vvip') return 'badge badge-danger'
  if (cat === 'vip') return 'badge badge-warn'
  if (cat === 'committee') return 'badge badge-primary'
  return 'badge'
}

onMounted(loadAll)
</script>

<template>
  <div>
    <EventTabs :event-id="eventId" />
    <div class="card" style="margin-bottom: 1rem;">
      <div style="display: flex; justify-content: space-between; gap: 1rem; flex-wrap: wrap; align-items: start;">
        <div>
          <RouterLink to="/events" style="font-size: 0.85rem;">← Kembali ke Daftar Event</RouterLink>
          <h1 style="margin-top: 0.25rem;">{{ eventInfo?.name || 'Daftar Tamu' }}</h1>
          <p class="subtitle" style="margin-bottom: 0;">
            Kode Event: <strong class="mono">{{ eventInfo?.event_code || '-' }}</strong>
            <span v-if="eventInfo?.hotel_name"> • {{ eventInfo.hotel_name }} — {{ eventInfo.room_name }}</span>
          </p>
        </div>
        <div class="badge badge-primary">Total: {{ guests.length }} tamu</div>
      </div>
    </div>

    <div v-if="error" class="alert alert-error">{{ error }}</div>
    <div v-if="message" class="alert alert-ok">{{ message }}</div>

    <div v-if="canManage" class="card" style="margin-bottom: 1rem;">
      <h2>Import Tamu dari Excel / CSV</h2>
      <p style="font-size: 0.86rem; color: var(--muted); margin-top: -0.4rem;">
        Khusus data <strong>tamu (orang)</strong>. Format: <span class="mono">.xlsx / .xls / .csv</span> (maks 5 MB).
        Kolom header: <span class="mono">nama_lengkap, instansi, kategori, telepon, catatan</span>.
      </p>
      <div style="display: flex; gap: 0.65rem; flex-wrap: wrap; align-items: center;">
        <input type="file" accept=".xlsx,.xls,.csv" @change="onFileChange" />
        <button type="button" class="btn btn-secondary btn-sm" :disabled="!importFile || importing" @click="runImport(true)">
          Pratinjau (Dry Run)
        </button>
        <button type="button" class="btn btn-sm" :disabled="!importFile || importing" @click="runImport(false)">
          {{ importing ? 'Mengimpor...' : 'Import Sekarang' }}
        </button>
      </div>

      <div v-if="importResult" class="alert alert-warn" style="margin-top: 0.75rem; margin-bottom: 0;">
        <strong>{{ importResult.dry_run ? 'Hasil Pratinjau:' : 'Hasil Import:' }}</strong>
        {{ importResult.total_valid }} baris valid
        <span v-if="!importResult.dry_run"> ({{ importResult.inserted }} tersimpan)</span>,
        {{ importResult.errors.length }} error.
        <ul v-if="importResult.errors.length" style="margin: 0.4rem 0 0 1.2rem; padding: 0;">
          <li v-for="e in importResult.errors.slice(0, 10)" :key="e.row">
            Baris {{ e.row }}: {{ e.message }}
          </li>
        </ul>
      </div>
    </div>

    <div v-if="canManage" class="card" style="margin-bottom: 1rem;">
      <h2>Tambah Tamu Manual</h2>
      <form @submit.prevent="addGuest">
        <div class="form-grid">
          <div class="field">
            <label for="g-name">Nama Lengkap</label>
            <input id="g-name" v-model="form.full_name" type="text" required />
          </div>
          <div class="field">
            <label for="g-inst">Instansi / Bank</label>
            <input id="g-inst" v-model="form.institution" type="text" />
          </div>
          <div class="field">
            <label for="g-cat">Kategori</label>
            <select id="g-cat" v-model="form.category">
              <option value="regular">Reguler</option>
              <option value="vip">VIP</option>
              <option value="vvip">VVIP</option>
              <option value="media">Media</option>
              <option value="committee">Panitia</option>
            </select>
          </div>
          <div class="field">
            <label for="g-phone">Telepon / WA</label>
            <input id="g-phone" v-model="form.phone" type="text" />
          </div>
        </div>
        <button type="submit" class="btn" :disabled="savingGuest">
          <span v-if="savingGuest" class="spinner spinner-sm spinner-light"></span>
          <span>{{ savingGuest ? 'Menyimpan...' : 'Tambah Tamu' }}</span>
        </button>
      </form>
    </div>

    <div class="card">
      <div style="display: flex; gap: 0.65rem; flex-wrap: wrap; align-items: end; margin-bottom: 1rem;">
        <div style="flex: 1; min-width: 180px;">
          <label for="g-search" style="font-size: 0.84rem; font-weight: 600;">Cari Tamu</label>
          <input id="g-search" v-model="search" type="text" placeholder="Nama, instansi, atau kode..." @keyup.enter="loadAll" />
        </div>
        <div style="min-width: 130px;">
          <label for="g-filter-cat" style="font-size: 0.84rem; font-weight: 600;">Kategori</label>
          <select id="g-filter-cat" v-model="categoryFilter" @change="loadAll">
            <option value="">Semua</option>
            <option value="vvip">VVIP</option>
            <option value="vip">VIP</option>
            <option value="regular">Reguler</option>
            <option value="media">Media</option>
            <option value="committee">Panitia</option>
          </select>
        </div>
        <div style="min-width: 130px;">
          <label for="g-sort" style="font-size: 0.84rem; font-weight: 600;">Urutkan</label>
          <select id="g-sort" v-model="sortBy" @change="loadAll">
            <option value="full_name">Nama</option>
            <option value="institution">Instansi</option>
            <option value="category">Kategori</option>
            <option value="invitation_code">Kode Undangan</option>
          </select>
        </div>
        <button type="button" class="btn btn-secondary" :disabled="loading" @click="loadAll">
          {{ loading ? 'Memuat...' : 'Terapkan' }}
        </button>
      </div>

      <div class="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Kode</th>
              <th>Nama</th>
              <th>Instansi</th>
              <th>Kategori</th>
              <th>Kursi</th>
              <th>Hadir</th>
              <th v-if="canManage">Aksi</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="g in guests" :key="g.id">
              <td class="mono">{{ g.invitation_code }}</td>
              <td>{{ g.full_name }}</td>
              <td>{{ g.institution || '-' }}</td>
              <td><span :class="categoryBadge(g.category)">{{ g.category.toUpperCase() }}</span></td>
              <td class="mono">{{ g.seat_label || 'Belum' }}</td>
              <td>
                <span :class="g.checked_in_at ? 'badge badge-ok' : 'badge'">
                  {{ g.checked_in_at ? 'Hadir' : 'Belum' }}
                </span>
              </td>
              <td v-if="canManage">
                <button type="button" class="btn btn-danger btn-sm" @click="removeGuest(g.id)">
                  Hapus
                </button>
              </td>
            </tr>
            <tr v-if="!loading && guests.length === 0">
              <td :colspan="canManage ? 7 : 6" style="text-align: center; color: var(--muted);">
                Belum ada tamu. Tambahkan manual atau import Excel/CSV di atas.
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>
  </div>
</template>
