<script setup lang="ts">
import { computed } from 'vue'
import { useAuthStore } from '../stores/auth'

const auth = useAuthStore()

const roleLabel = computed(() => {
  switch (auth.user?.role) {
    case 'super_admin':
      return 'Super Admin'
    case 'admin':
      return 'Admin Event'
    case 'staff':
      return 'Petugas Check-in'
    default:
      return '-'
  }
})
</script>

<template>
  <div>
    <div class="card" style="margin-bottom: 1rem;">
      <h1>Halo, {{ auth.user?.full_name }}</h1>
      <p class="subtitle">
        Masuk sebagai <strong>{{ roleLabel }}</strong>
        <span v-if="auth.user?.totp_enabled" class="badge badge-ok" style="margin-left: 0.5rem;">
          2FA Aktif
        </span>
      </p>

      <div class="alert alert-warn" style="margin-bottom: 0;">
        <strong>Aturan Data:</strong> Import Excel khusus untuk data <strong>tamu (orang)</strong>.
        Data <strong>hotel &amp; ukuran ruangan</strong> hanya dapat ditambah/diubah oleh
        <strong>Super Admin</strong>.
      </div>
    </div>

    <div class="grid-cards">
      <div v-if="auth.isSuperAdmin" class="card card-interactive">
        <h3>Kelola Akun</h3>
        <p style="font-size: 0.9rem; color: var(--muted);">
          Buat akun admin/petugas, reset 2FA, aktifkan/nonaktifkan, dan lihat audit log.
        </p>
        <RouterLink to="/users" class="btn btn-sm">Buka</RouterLink>
      </div>

      <div v-if="auth.isSuperAdmin" class="card card-interactive">
        <h3>Venue &amp; Ruangan</h3>
        <p style="font-size: 0.9rem; color: var(--muted);">
          Kelola daftar hotel/gedung, ukuran ruangan (P×L m), dan status verifikasi lapangan.
        </p>
        <RouterLink to="/venues" class="btn btn-sm">Buka</RouterLink>
      </div>

      <div class="card card-interactive">
        <h3>Event &amp; Tamu</h3>
        <p style="font-size: 0.9rem; color: var(--muted);">
          Buat/duplikasi/arsipkan event, buka dengan kode event, kelola tamu VIP, dan import Excel/CSV tamu.
        </p>
        <RouterLink to="/events" class="btn btn-sm">Buka</RouterLink>
      </div>

      <div class="card card-interactive">
        <h3>Denah &amp; Kursi</h3>
        <p style="font-size: 0.9rem; color: var(--muted);">
          Pilih event lalu atur posisi meja drag-and-drop, tetapkan kursi tamu, atau gunakan Auto-Assign VIP.
        </p>
        <RouterLink to="/events" class="btn btn-secondary btn-sm">Pilih Event</RouterLink>
      </div>

      <div class="card card-interactive">
        <h3>Desain Undangan &amp; QR</h3>
        <p style="font-size: 0.9rem; color: var(--muted);">
          Kustomisasi kartu undangan Bank Indonesia dan cetak PDF A4 berisi QR Code unik tiap tamu.
        </p>
        <RouterLink to="/events" class="btn btn-secondary btn-sm">Pilih Event</RouterLink>
      </div>

      <div class="card card-interactive">
        <h3>Check-in Tamu</h3>
        <p style="font-size: 0.9rem; color: var(--muted);">
          Scan QR via scanner USB / kamera atau pencarian manual dengan pantauan kehadiran langsung.
        </p>
        <RouterLink to="/events" class="btn btn-accent btn-sm">Pilih Event</RouterLink>
      </div>
    </div>
  </div>
</template>
