<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { apiFetch, type AuditLogItem, type Role, type UserListItem } from '../api/client'

const users = ref<UserListItem[]>([])
const logs = ref<AuditLogItem[]>([])
const search = ref('')
const roleFilter = ref('')
const loading = ref(false)
const error = ref('')
const message = ref('')

const form = ref({
  username: '',
  full_name: '',
  email: '',
  password: '',
  role: 'staff' as Exclude<Role, 'super_admin'>,
})

async function loadData() {
  loading.value = true
  error.value = ''
  try {
    const qs = new URLSearchParams()
    if (search.value.trim()) qs.set('search', search.value.trim())
    if (roleFilter.value) qs.set('role', roleFilter.value)
    const [u, l] = await Promise.all([
      apiFetch<UserListItem[]>(`/users?${qs.toString()}`),
      apiFetch<AuditLogItem[]>('/audit-logs?limit=25'),
    ])
    users.value = u
    logs.value = l
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal memuat data akun'
  } finally {
    loading.value = false
  }
}

async function createUser() {
  error.value = ''
  message.value = ''
  try {
    await apiFetch<UserListItem>('/users', {
      method: 'POST',
      body: JSON.stringify({
        username: form.value.username,
        full_name: form.value.full_name,
        email: form.value.email || null,
        password: form.value.password,
        role: form.value.role,
        event_ids: [],
      }),
    })
    message.value = 'Akun berhasil dibuat.'
    form.value = { username: '', full_name: '', email: '', password: '', role: 'staff' }
    await loadData()
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal membuat akun'
  }
}

async function toggleActive(user: UserListItem) {
  error.value = ''
  message.value = ''
  try {
    await apiFetch<UserListItem>(`/users/${user.id}`, {
      method: 'PATCH',
      body: JSON.stringify({ is_active: !user.is_active }),
    })
    await loadData()
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal mengubah status akun'
  }
}

async function reset2fa(user: UserListItem) {
  error.value = ''
  message.value = ''
  try {
    await apiFetch<UserListItem>(`/users/${user.id}`, {
      method: 'PATCH',
      body: JSON.stringify({ reset_2fa: true }),
    })
    message.value = `2FA untuk ${user.username} berhasil direset.`
    await loadData()
  } catch (err) {
    error.value = err instanceof Error ? err.message : 'Gagal mereset 2FA'
  }
}

function formatRole(role: Role) {
  if (role === 'super_admin') return 'Super Admin'
  if (role === 'admin') return 'Admin'
  return 'Petugas'
}

function formatTime(iso: string | null) {
  if (!iso) return '-'
  return new Date(iso).toLocaleString('id-ID')
}

onMounted(loadData)
</script>

<template>
  <div>
    <div class="card" style="margin-bottom: 1rem;">
      <h1>Kelola Akun</h1>
      <p class="subtitle">Khusus Super Admin — buat akun admin &amp; petugas check-in</p>

      <div v-if="error" class="alert alert-error">{{ error }}</div>
      <div v-if="message" class="alert alert-ok">{{ message }}</div>

      <form @submit.prevent="createUser">
        <div class="form-grid">
          <div class="field">
            <label for="new-username">Username</label>
            <input id="new-username" v-model="form.username" type="text" required placeholder="budi.checkin" />
          </div>
          <div class="field">
            <label for="new-name">Nama Lengkap</label>
            <input id="new-name" v-model="form.full_name" type="text" required />
          </div>
          <div class="field">
            <label for="new-email">Email (opsional)</label>
            <input id="new-email" v-model="form.email" type="email" />
          </div>
          <div class="field">
            <label for="new-role">Peran</label>
            <select id="new-role" v-model="form.role">
              <option value="staff">Petugas Check-in</option>
              <option value="admin">Admin Event (wajib 2FA)</option>
            </select>
          </div>
          <div class="field">
            <label for="new-pw">Kata Sandi Awal (min. 12 karakter)</label>
            <input id="new-pw" v-model="form.password" type="password" required minlength="12" />
          </div>
        </div>
        <button type="submit" class="btn">Tambah Akun</button>
      </form>
    </div>

    <div class="card" style="margin-bottom: 1rem;">
      <div style="display: flex; gap: 0.75rem; flex-wrap: wrap; align-items: end; margin-bottom: 1rem;">
        <div style="flex: 1; min-width: 180px;">
          <label for="search-user" style="font-size: 0.84rem; font-weight: 600;">Cari</label>
          <input id="search-user" v-model="search" type="text" placeholder="Username atau nama..." @keyup.enter="loadData" />
        </div>
        <div style="min-width: 160px;">
          <label for="filter-role" style="font-size: 0.84rem; font-weight: 600;">Peran</label>
          <select id="filter-role" v-model="roleFilter" @change="loadData">
            <option value="">Semua</option>
            <option value="super_admin">Super Admin</option>
            <option value="admin">Admin</option>
            <option value="staff">Petugas</option>
          </select>
        </div>
        <button type="button" class="btn btn-secondary" @click="loadData" :disabled="loading">
          {{ loading ? 'Memuat...' : 'Filter' }}
        </button>
      </div>

      <div class="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Username</th>
              <th>Nama</th>
              <th>Peran</th>
              <th>2FA</th>
              <th>Status</th>
              <th>Login Terakhir</th>
              <th>Aksi</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="u in users" :key="u.id">
              <td class="mono">{{ u.username }}</td>
              <td>{{ u.full_name }}</td>
              <td><span class="badge badge-primary">{{ formatRole(u.role) }}</span></td>
              <td>
                <span :class="u.totp_enabled ? 'badge badge-ok' : 'badge badge-warn'">
                  {{ u.totp_enabled ? 'Aktif' : 'Belum' }}
                </span>
              </td>
              <td>
                <span :class="u.is_active ? 'badge badge-ok' : 'badge badge-danger'">
                  {{ u.is_active ? 'Aktif' : 'Nonaktif' }}
                </span>
              </td>
              <td>{{ formatTime(u.last_login_at) }}</td>
              <td>
                <div class="row-actions">
                  <button
                    v-if="u.role !== 'super_admin'"
                    type="button"
                    class="btn btn-secondary btn-sm"
                    @click="toggleActive(u)"
                  >
                    {{ u.is_active ? 'Nonaktifkan' : 'Aktifkan' }}
                  </button>
                  <button
                    v-if="u.totp_enabled && u.role !== 'super_admin'"
                    type="button"
                    class="btn btn-danger btn-sm"
                    @click="reset2fa(u)"
                  >
                    Reset 2FA
                  </button>
                </div>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>

    <div class="card">
      <h2>Audit Log Terbaru</h2>
      <div class="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Waktu</th>
              <th>Aksi</th>
              <th>Entitas</th>
              <th>ID</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="item in logs" :key="item.id">
              <td>{{ formatTime(item.created_at) }}</td>
              <td class="mono">{{ item.action }}</td>
              <td>{{ item.entity_type }}</td>
              <td class="mono">{{ item.entity_id || '-' }}</td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>
  </div>
</template>
