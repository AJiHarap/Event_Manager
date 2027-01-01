<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import {
  apiFetch,
  type CheckInOverview,
  type CheckInResult,
  type GuestItem,
} from '../api/client'
import EventTabs from '../components/EventTabs.vue'
import { useAuthStore } from '../stores/auth'

const route = useRoute()
const auth = useAuthStore()
const eventId = computed(() => String(route.params.eventId || ''))
const canManage = computed(() => auth.user?.role === 'super_admin' || auth.user?.role === 'admin')

const overview = ref<CheckInOverview | null>(null)
const loading = ref(false)
const scanning = ref(false)
const error = ref('')
const lastResult = ref<CheckInResult | null>(null)

const scanInput = ref('')
const scanInputRef = ref<HTMLInputElement | null>(null)
const manualSearch = ref('')
const manualResults = ref<GuestItem[]>([])
const searching = ref(false)

// Optional camera QR scanner (uses BarcodeDetector API when browser supports it)
const cameraActive = ref(false)
const cameraError = ref('')
const videoRef = ref<HTMLVideoElement | null>(null)
let mediaStream: MediaStream | null = null
let cameraLoopId: number | null = null
let pollTimer: number | null = null

const attendancePercent = computed(() => {
  if (!overview.value || overview.value.total_guests === 0) return 0
  return Math.round((overview.value.checked_in_count / overview.value.total_guests) * 100)
})

async function loadOverview() {
  loading.value = true
  try {
    overview.value = await apiFetch<CheckInOverview>(`/events/${eventId.value}/checkins`)
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal memuat status check-in'
  } finally {
    loading.value = false
  }
}

async function submitScan(raw: string, method: 'qr_usb' | 'qr_camera' | 'manual') {
  const value = raw.trim()
  if (!value) return
  scanning.value = true
  error.value = ''
  try {
    const res = await apiFetch<CheckInResult>(`/events/${eventId.value}/checkins`, {
      method: 'POST',
      body: JSON.stringify({
        qr_token: value,
        method,
      }),
    })
    lastResult.value = res
    scanInput.value = ''
    await loadOverview()
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal melakukan check-in'
    lastResult.value = null
  } finally {
    scanning.value = false
    scanInputRef.value?.focus()
  }
}

async function manualCheckIn(guest: GuestItem) {
  scanning.value = true
  error.value = ''
  try {
    const res = await apiFetch<CheckInResult>(`/events/${eventId.value}/checkins`, {
      method: 'POST',
      body: JSON.stringify({ guest_id: guest.id, method: 'manual' }),
    })
    lastResult.value = res
    manualSearch.value = ''
    manualResults.value = []
    await loadOverview()
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal check-in manual'
  } finally {
    scanning.value = false
  }
}

async function searchManual() {
  const q = manualSearch.value.trim()
  if (!q) {
    manualResults.value = []
    return
  }
  searching.value = true
  try {
    const qs = new URLSearchParams({ search: q, limit: '15' })
    manualResults.value = await apiFetch<GuestItem[]>(`/events/${eventId.value}/guests?${qs.toString()}`)
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal mencari tamu'
  } finally {
    searching.value = false
  }
}

async function undoCheckIn(guestId: string, name: string) {
  if (!confirm(`Batalkan status check-in untuk "${name}"?`)) return
  error.value = ''
  try {
    await apiFetch(`/events/${eventId.value}/checkins/${guestId}`, { method: 'DELETE' })
    await loadOverview()
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal membatalkan check-in'
  }
}

async function startCamera() {
  cameraError.value = ''
  if (!('BarcodeDetector' in window)) {
    cameraError.value =
      'Browser ini belum mendukung pemindaian kamera otomatis (BarcodeDetector). Gunakan scanner USB atau pencarian manual.'
    return
  }
  try {
    mediaStream = await navigator.mediaDevices.getUserMedia({
      video: { facingMode: 'environment' },
    })
    cameraActive.value = true
    await new Promise((r) => setTimeout(r, 50))
    if (videoRef.value) {
      videoRef.value.srcObject = mediaStream
      await videoRef.value.play()
    }
    const DetectorCtor = (window as unknown as {
      BarcodeDetector: new (opts: { formats: string[] }) => {
        detect: (source: HTMLVideoElement) => Promise<Array<{ rawValue: string }>>
      }
    }).BarcodeDetector
    const detector = new DetectorCtor({ formats: ['qr_code'] })
    let cooldown = false

    const tick = async () => {
      if (!cameraActive.value || !videoRef.value) return
      if (!cooldown && videoRef.value.readyState >= 2) {
        try {
          const codes = await detector.detect(videoRef.value)
          if (codes.length > 0 && codes[0].rawValue) {
            cooldown = true
            await submitScan(codes[0].rawValue, 'qr_camera')
            setTimeout(() => { cooldown = false }, 1800)
          }
        } catch {
          // ignore frame detection errors
        }
      }
      cameraLoopId = requestAnimationFrame(tick)
    }
    cameraLoopId = requestAnimationFrame(tick)
  } catch (err) {
    cameraError.value = err instanceof Error ? err.message : 'Gagal membuka kamera'
    stopCamera()
  }
}

function stopCamera() {
  cameraActive.value = false
  if (cameraLoopId !== null) {
    cancelAnimationFrame(cameraLoopId)
    cameraLoopId = null
  }
  if (mediaStream) {
    mediaStream.getTracks().forEach((t) => t.stop())
    mediaStream = null
  }
}

function formatTime(iso: string) {
  return new Date(iso).toLocaleTimeString('id-ID', {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  })
}

onMounted(() => {
  loadOverview()
  scanInputRef.value?.focus()
  pollTimer = window.setInterval(loadOverview, 10000)
})

onBeforeUnmount(() => {
  stopCamera()
  if (pollTimer !== null) clearInterval(pollTimer)
})
</script>

<template>
  <div>
    <EventTabs :event-id="eventId" />

    <!-- Live Stats Header -->
    <div class="card" style="margin-bottom: 1rem;">
      <div style="display: flex; justify-content: space-between; align-items: center; gap: 1rem; flex-wrap: wrap;">
        <div>
          <h1 style="margin-bottom: 0.25rem; display: flex; align-items: center; gap: 0.55rem;">
            <span class="live-dot"></span>
            Check-in Tamu
          </h1>
          <p class="subtitle" style="margin-bottom: 0;">
            Scan QR Code dengan scanner USB, kamera perangkat, atau cari nama tamu secara manual.
          </p>
        </div>
        <button type="button" class="btn btn-secondary btn-sm" :disabled="loading" @click="loadOverview">
          <span v-if="loading" class="spinner spinner-sm"></span>
          <span>Segarkan</span>
        </button>
      </div>

      <div v-if="overview" style="margin-top: 1rem;">
        <div class="grid-cards" style="margin-bottom: 0.9rem;">
          <div class="card" style="padding: 1rem;">
            <div class="stat-value">{{ overview.checked_in_count }}</div>
            <div class="stat-label">Sudah Hadir</div>
          </div>
          <div class="card" style="padding: 1rem;">
            <div class="stat-value">{{ overview.total_guests - overview.checked_in_count }}</div>
            <div class="stat-label">Belum Hadir</div>
          </div>
          <div class="card" style="padding: 1rem;">
            <div class="stat-value">{{ attendancePercent }}%</div>
            <div class="stat-label">Persentase Kehadiran ({{ overview.total_guests }} total)</div>
          </div>
        </div>
        <div class="progress-track">
          <div class="progress-fill" :style="{ width: `${attendancePercent}%` }"></div>
        </div>
      </div>
    </div>

    <!-- Scan Feedback -->
    <div v-if="error" class="alert alert-error pop-in">{{ error }}</div>
    <div
      v-if="lastResult"
      class="card pop-in"
      :style="{
        marginBottom: '1rem',
        borderLeft: `6px solid ${lastResult.status === 'checked_in' ? 'var(--ok)' : 'var(--warn)'}`,
        background: lastResult.status === 'checked_in' ? 'var(--ok-bg)' : 'var(--warn-bg)',
      }"
    >
      <div style="display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 0.75rem;">
        <div>
          <strong style="font-size: 1.1rem;">{{ lastResult.message }}</strong>
          <div style="font-size: 0.9rem; color: var(--muted); margin-top: 0.2rem;">
            {{ lastResult.guest.institution || '-' }} · {{ lastResult.guest.category.toUpperCase() }}
            <span v-if="lastResult.guest.seat_label"> · Kursi <strong>{{ lastResult.guest.seat_label }}</strong></span>
          </div>
        </div>
        <span :class="lastResult.status === 'checked_in' ? 'badge badge-ok' : 'badge badge-warn'">
          {{ lastResult.status === 'checked_in' ? 'CHECK-IN BERHASIL' : 'SUDAH CHECK-IN' }}
        </span>
      </div>
    </div>

    <!-- Scanner Controls -->
    <div class="grid-cards" style="margin-bottom: 1rem;">
      <div class="card">
        <h3>Scan QR / USB Scanner</h3>
        <p style="font-size: 0.85rem; color: var(--muted); margin-top: -0.4rem;">
          Arahkan scanner USB ke kotak ini, atau ketik kode undangan lalu tekan Enter.
        </p>
        <form style="display: flex; gap: 0.5rem;" @submit.prevent="submitScan(scanInput, 'qr_usb')">
          <input
            ref="scanInputRef"
            v-model="scanInput"
            type="text"
            placeholder="Scan QR token atau kode T-XXXXXX..."
            autocomplete="off"
          />
          <button type="submit" class="btn" :disabled="scanning || !scanInput.trim()">
            <span v-if="scanning" class="spinner spinner-sm spinner-light"></span>
            <span>Proses</span>
          </button>
        </form>

        <div style="margin-top: 0.85rem;">
          <button v-if="!cameraActive" type="button" class="btn btn-accent btn-sm" @click="startCamera">
            Aktifkan Kamera QR
          </button>
          <button v-else type="button" class="btn btn-secondary btn-sm" @click="stopCamera">
            Tutup Kamera
          </button>
          <div v-if="cameraError" class="alert alert-warn" style="margin-top: 0.65rem; margin-bottom: 0;">
            {{ cameraError }}
          </div>
          <video
            v-show="cameraActive"
            ref="videoRef"
            playsinline
            muted
            style="width: 100%; max-height: 240px; border-radius: 8px; margin-top: 0.65rem; background: #0f172a;"
          ></video>
        </div>
      </div>

      <div class="card">
        <h3>Check-in Manual</h3>
        <p style="font-size: 0.85rem; color: var(--muted); margin-top: -0.4rem;">
          Cari nama, instansi, atau kode undangan jika tamu lupa membawa QR.
        </p>
        <form style="display: flex; gap: 0.5rem;" @submit.prevent="searchManual">
          <input
            v-model="manualSearch"
            type="text"
            placeholder="Cari nama tamu..."
            @input="searchManual"
          />
          <button type="submit" class="btn btn-secondary" :disabled="searching">
            <span v-if="searching" class="spinner spinner-sm"></span>
            <span>Cari</span>
          </button>
        </form>

        <div v-if="manualResults.length" style="margin-top: 0.75rem; display: flex; flex-direction: column; gap: 0.4rem;">
          <div
            v-for="g in manualResults"
            :key="g.id"
            style="display: flex; justify-content: space-between; align-items: center; gap: 0.5rem; padding: 0.5rem 0.65rem; background: #f8fafc; border: 1px solid var(--border); border-radius: 8px;"
          >
            <div>
              <strong>{{ g.full_name }}</strong>
              <div style="font-size: 0.78rem; color: var(--muted);">
                {{ g.institution || '-' }} · {{ g.invitation_code }}
                <span v-if="g.seat_label"> · Kursi {{ g.seat_label }}</span>
              </div>
            </div>
            <span v-if="g.checked_in_at" class="badge badge-ok">Hadir</span>
            <button v-else type="button" class="btn btn-sm" :disabled="scanning" @click="manualCheckIn(g)">
              Check-in
            </button>
          </div>
        </div>
      </div>
    </div>

    <!-- Recent Check-ins -->
    <div class="card">
      <h3>Riwayat Check-in Terbaru</h3>
      <div class="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Waktu</th>
              <th>Nama Tamu</th>
              <th>Instansi</th>
              <th>Kategori</th>
              <th>Kursi</th>
              <th>Metode</th>
              <th v-if="canManage">Aksi</th>
            </tr>
          </thead>
          <tbody>
            <tr v-if="!overview?.recent.length">
              <td :colspan="canManage ? 7 : 6" style="color: var(--muted);">Belum ada tamu yang check-in.</td>
            </tr>
            <tr v-for="item in overview?.recent" :key="item.id">
              <td class="mono">{{ formatTime(item.checked_in_at) }}</td>
              <td><strong>{{ item.full_name }}</strong></td>
              <td>{{ item.institution || '-' }}</td>
              <td><span class="badge badge-primary">{{ item.category.toUpperCase() }}</span></td>
              <td>{{ item.seat_label || '-' }}</td>
              <td><span class="badge">{{ item.method }}</span></td>
              <td v-if="canManage">
                <button type="button" class="btn btn-secondary btn-sm" @click="undoCheckIn(item.guest_id, item.full_name)">
                  Batalkan
                </button>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>
  </div>
</template>
