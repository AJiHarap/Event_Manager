-- Seed default roles and preloaded Bengkulu venues (all marked unverified)

INSERT INTO roles (id, name, description) VALUES
    (1, 'super_admin', 'Pengelola penuh akun, hotel/ruangan, dan seluruh event'),
    (2, 'admin',       'Pengelola event, tamu, denah meja, dan undangan untuk event yang ditugaskan'),
    (3, 'staff',       'Petugas check-in untuk event yang ditugaskan')
ON CONFLICT (id) DO NOTHING;

INSERT INTO hotels (name, city) VALUES
    ('Mercure Bengkulu', 'Bengkulu'),
    ('Hotel Santika Bengkulu', 'Bengkulu'),
    ('Grage Hotel Bengkulu', 'Bengkulu')
ON CONFLICT (name) DO NOTHING;

-- Mercure Grand Ballroom: 956 m2, estimated 36 x 26.5 m (unverified)
INSERT INTO rooms (hotel_id, name, area_m2, length_m, width_m, is_verified, notes)
SELECT id, 'Grand Ballroom', 956.00, 36.00, 26.50, FALSE, 'Estimasi awal, belum diverifikasi di lokasi'
FROM hotels WHERE name = 'Mercure Bengkulu'
ON CONFLICT (hotel_id, name) DO NOTHING;

-- Mercure Jawa Room: 174 m2, estimated 15 x 11.6 m (unverified)
INSERT INTO rooms (hotel_id, name, area_m2, length_m, width_m, is_verified, notes)
SELECT id, 'Jawa Room', 174.00, 15.00, 11.60, FALSE, 'Estimasi awal, belum diverifikasi di lokasi'
FROM hotels WHERE name = 'Mercure Bengkulu'
ON CONFLICT (hotel_id, name) DO NOTHING;

-- Santika Bencoolen Ballroom: about 303 m2, estimated 20 x 15 m (unverified)
INSERT INTO rooms (hotel_id, name, area_m2, length_m, width_m, is_verified, notes)
SELECT id, 'Bencoolen Ballroom', 303.00, 20.00, 15.00, FALSE, 'Estimasi sekitar 303 m2, belum diverifikasi di lokasi'
FROM hotels WHERE name = 'Hotel Santika Bengkulu'
ON CONFLICT (hotel_id, name) DO NOTHING;

-- Grage: size left blank for super_admin to enter (unverified)
INSERT INTO rooms (hotel_id, name, area_m2, length_m, width_m, is_verified, notes)
SELECT id, 'Ballroom', NULL, NULL, NULL, FALSE, 'Ukuran belum diisi — hanya super admin yang dapat mengisi'
FROM hotels WHERE name = 'Grage Hotel Bengkulu'
ON CONFLICT (hotel_id, name) DO NOTHING;
