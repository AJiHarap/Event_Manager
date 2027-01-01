<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import {
  apiFetch,
  type BatchInvitationsResponse,
  type InvitationFields,
} from '../api/client'
import EventTabs from '../components/EventTabs.vue'
import { useAuthStore } from '../stores/auth'

const route = useRoute()
const auth = useAuthStore()
const eventId = computed(() => String(route.params.eventId || ''))
const canManage = computed(() => auth.user?.role === 'super_admin' || auth.user?.role === 'admin')

const batch = ref<BatchInvitationsResponse | null>(null)
const loading = ref(false)
const saving = ref(false)
const error = ref('')
const message = ref('')
const filterCategory = ref('')

const orientation = ref<'portrait' | 'landscape'>('portrait')
const widthMm = ref(148)
const heightMm = ref(210)
const fields = ref<InvitationFields>({
  title: 'UNDANGAN RESMI',
  subtitle: 'Kantor Perwakilan Bank Indonesia',
  greeting: 'Kepada Yth. Bapak/Ibu/Saudara/i',
  footer: 'Harap menunjukkan QR Code ini saat registrasi kehadiran.',
  accent_color: '#0f3a60',
  secondary_color: '#0f766e',
  show_institution: true,
  show_category: true,
  show_seat: true,
  show_date: true,
  show_venue: true,
})

const filteredCards = computed(() => {
  const all = batch.value?.cards || []
  if (!filterCategory.value) return all
  return all.filter((c) => c.category === filterCategory.value)
})

const formattedDate = computed(() => {
  if (!batch.value?.starts_at) return ''
  return new Date(batch.value.starts_at).toLocaleString('id-ID', {
    dateStyle: 'full',
    timeStyle: 'short',
  })
})

async function loadInvitations() {
  loading.value = true
  error.value = ''
  try {
    const res = await apiFetch<BatchInvitationsResponse>(`/events/${eventId.value}/invitations/batch`)
    batch.value = res
    orientation.value = res.design.orientation
    widthMm.value = res.design.width_mm
    heightMm.value = res.design.height_mm
    fields.value = {
      ...fields.value,
      ...res.design.fields_json,
    }
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal memuat desain undangan'
  } finally {
    loading.value = false
  }
}

async function saveDesign() {
  saving.value = true
  error.value = ''
  message.value = ''
  try {
    await apiFetch(`/events/${eventId.value}/invitation-design`, {
      method: 'PUT',
      body: JSON.stringify({
        width_mm: Number(widthMm.value) || 148,
        height_mm: Number(heightMm.value) || 210,
        orientation: orientation.value,
        fields_json: fields.value,
      }),
    })
    message.value = 'Desain undangan berhasil disimpan.'
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal menyimpan desain'
  } finally {
    saving.value = false
  }
}

function printCards() {
  window.print()
}

onMounted(loadInvitations)
</script>

<template>
  <div>
    <EventTabs :event-id="eventId" />

    <div class="card no-print" style="margin-bottom: 1rem;">
      <div style="display: flex; justify-content: space-between; align-items: start; gap: 1rem; flex-wrap: wrap;">
        <div>
          <h1>Desain Undangan &amp; QR{{ batch ? ` — ${batch.event_name}` : '' }}</h1>
          <p class="subtitle" style="margin-bottom: 0;">
            Sesuaikan teks &amp; tampilan kartu, lalu cetak ke PDF A4 berisi QR unik setiap tamu.
          </p>
        </div>
        <div style="display: flex; gap: 0.5rem; flex-wrap: wrap;">
          <button type="button" class="btn btn-accent" :disabled="!filteredCards.length" @click="printCards">
            Cetak / Simpan PDF ({{ filteredCards.length }})
          </button>
        </div>
      </div>

      <div v-if="error" class="alert alert-error" style="margin-top: 0.75rem;">{{ error }}</div>
      <div v-if="message" class="alert alert-ok" style="margin-top: 0.75rem;">{{ message }}</div>

      <div v-if="loading && !batch" class="loading-banner" style="margin-top: 0.75rem;">
        <span class="spinner"></span>
        <span>Menyiapkan pratinjau undangan &amp; QR Code tamu...</span>
      </div>

      <form v-if="canManage && batch" style="margin-top: 1rem;" @submit.prevent="saveDesign">
        <div class="form-grid">
          <div class="field">
            <label>Judul Kartu</label>
            <input v-model="fields.title" type="text" />
          </div>
          <div class="field">
            <label>Subjudul / Instansi</label>
            <input v-model="fields.subtitle" type="text" />
          </div>
          <div class="field">
            <label>Sapaan</label>
            <input v-model="fields.greeting" type="text" />
          </div>
          <div class="field">
            <label>Catatan Bawah</label>
            <input v-model="fields.footer" type="text" />
          </div>
          <div class="field">
            <label>Warna Utama</label>
            <input v-model="fields.accent_color" type="color" style="height: 42px; padding: 4px;" />
          </div>
          <div class="field">
            <label>Warna Aksen</label>
            <input v-model="fields.secondary_color" type="color" style="height: 42px; padding: 4px;" />
          </div>
          <div class="field">
            <label>Orientasi</label>
            <select v-model="orientation">
              <option value="portrait">Potret (A5 / A6)</option>
              <option value="landscape">Lanskap</option>
            </select>
          </div>
          <div class="field">
            <label>Filter Cetak Kategori</label>
            <select v-model="filterCategory">
              <option value="">Semua Tamu</option>
              <option value="vvip">VVIP</option>
              <option value="vip">VIP</option>
              <option value="regular">Reguler</option>
              <option value="media">Media</option>
              <option value="committee">Panitia</option>
            </select>
          </div>
        </div>

        <div style="display: flex; gap: 1rem; flex-wrap: wrap; margin-bottom: 1rem; font-size: 0.88rem;">
          <label><input v-model="fields.show_institution" type="checkbox" /> Instansi Tamu</label>
          <label><input v-model="fields.show_category" type="checkbox" /> Badge Kategori</label>
          <label><input v-model="fields.show_seat" type="checkbox" /> Nomor Kursi</label>
          <label><input v-model="fields.show_date" type="checkbox" /> Tanggal Acara</label>
          <label><input v-model="fields.show_venue" type="checkbox" /> Lokasi Ruangan</label>
        </div>

        <button type="submit" class="btn" :disabled="saving">
          <span v-if="saving" class="spinner spinner-sm spinner-light"></span>
          <span>Simpan Desain</span>
        </button>
      </form>
    </div>

    <div v-if="batch && !filteredCards.length" class="card no-print">
      <p style="margin: 0; color: var(--muted);">
        Belum ada tamu untuk dicetak. Tambahkan tamu di tab <strong>Tamu &amp; Import</strong>.
      </p>
    </div>

    <!-- Printable Grid -->
    <div v-if="filteredCards.length" class="print-grid">
      <article
        v-for="card in filteredCards"
        :key="card.guest_id"
        class="invitation-card"
        :style="{
          borderTop: `6px solid ${fields.accent_color || '#0f3a60'}`,
        }"
      >
        <div class="inv-header">
          <div class="inv-title" :style="{ color: fields.accent_color || '#0f3a60' }">
            {{ fields.title }}
          </div>
          <div class="inv-subtitle">{{ fields.subtitle }}</div>
        </div>

        <div class="inv-event">
          {{ batch?.event_name }}
        </div>

        <div class="inv-body">
          <div class="inv-greeting">{{ fields.greeting }}</div>
          <div class="inv-name">{{ card.full_name }}</div>
          <div v-if="fields.show_institution && card.institution" class="inv-inst">
            {{ card.institution }}
          </div>

          <div class="inv-badges">
            <span
              v-if="fields.show_category"
              class="badge"
              :style="{
                background: `${fields.secondary_color || '#0f766e'}1a`,
                color: fields.secondary_color || '#0f766e',
              }"
            >
              {{ card.category.toUpperCase() }}
            </span>
            <span v-if="fields.show_seat" class="badge badge-primary">
              Kursi: {{ card.seat_label || 'Menyusul' }}
            </span>
          </div>
        </div>

        <div v-if="(fields.show_date && formattedDate) || (fields.show_venue && batch?.venue_label)" class="inv-meta">
          <div v-if="fields.show_date && formattedDate">{{ formattedDate }}</div>
          <div v-if="fields.show_venue && batch?.venue_label">{{ batch.venue_label }}</div>
        </div>

        <div class="inv-qr-wrap">
          <div class="inv-qr" v-html="card.qr_svg"></div>
          <div class="inv-code mono">{{ card.invitation_code }}</div>
        </div>

        <div class="inv-footer">{{ fields.footer }}</div>
      </article>
    </div>
  </div>
</template>

<style scoped>
.print-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(290px, 1fr));
  gap: 1rem;
}

.invitation-card {
  background: #ffffff;
  border: 1px solid var(--border);
  border-radius: 12px;
  padding: 1.25rem;
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;
  gap: 0.65rem;
  box-shadow: 0 2px 10px rgba(15, 23, 42, 0.06);
}

.inv-title {
  font-size: 0.85rem;
  font-weight: 800;
  letter-spacing: 0.14em;
}

.inv-subtitle {
  font-size: 0.78rem;
  color: var(--muted);
}

.inv-event {
  font-size: 1.05rem;
  font-weight: 700;
  color: var(--text);
  padding: 0.35rem 0.6rem;
  border-top: 1px solid var(--border);
  border-bottom: 1px solid var(--border);
  width: 100%;
}

.inv-greeting {
  font-size: 0.78rem;
  color: var(--muted);
}

.inv-name {
  font-size: 1.15rem;
  font-weight: 800;
  color: var(--text);
  margin-top: 0.15rem;
}

.inv-inst {
  font-size: 0.86rem;
  color: var(--muted);
}

.inv-badges {
  display: flex;
  gap: 0.4rem;
  justify-content: center;
  flex-wrap: wrap;
  margin-top: 0.4rem;
}

.inv-meta {
  font-size: 0.78rem;
  color: var(--muted);
  line-height: 1.4;
}

.inv-qr-wrap {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 0.25rem;
  margin-top: 0.2rem;
}

.inv-qr :deep(svg) {
  width: 120px;
  height: 120px;
  display: block;
}

.inv-code {
  font-size: 0.76rem;
  color: var(--muted);
  letter-spacing: 0.08em;
}

.inv-footer {
  font-size: 0.72rem;
  color: var(--muted);
  max-width: 240px;
}
</style>
