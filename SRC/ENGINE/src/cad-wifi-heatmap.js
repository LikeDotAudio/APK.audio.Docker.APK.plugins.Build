// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.

const CAD_HOST_PROTOCOL = 'cad.like.audio/host@1';

const METRES_PER_UNIT = {
  m: 1.0,
  mm: 0.001,
  cm: 0.01,
  in: 0.0254,
  ft: 0.3048
};

// Standard Wi-Fi Power to Distance Model (Log-Distance Path Loss)
function signalPctToDbm(pct) {
  const val = Number(pct);
  if (isNaN(val)) return -75.0;
  return Math.round(((val / 2.0) - 100.0) * 10) / 10;
}

function rssiToDistanceM(dbm, txRefDbm = -42.0, pathLossN = 2.8) {
  try {
    const exp = (txRefDbm - dbm) / (10.0 * pathLossN);
    const dist = Math.pow(10.0, exp);
    return Math.round(Math.max(1.5, Math.min(80.0, dist)) * 10) / 10;
  } catch {
    return 10.0;
  }
}

function dbmToColor(dbm) {
  if (dbm >= -55.0) return '#10b981'; // Emerald - Excellent
  if (dbm >= -67.0) return '#06b6d4'; // Cyan - Good
  if (dbm >= -75.0) return '#f59e0b'; // Amber - Fair
  if (dbm >= -85.0) return '#ef4444'; // Coral Red - Poor
  return '#7c3aed';                  // Deep Violet - Dead Zone / Shadow
}

// Bluetooth RSSI to Distance Model (Log-Distance Path Loss in indoor studio environment)
function rssiToBtDistanceM(rssi, txRefDbm = -59.0, pathLossN = 2.2) {
  const val = Number(rssi);
  if (isNaN(val)) return 3.5;
  try {
    const exp = (txRefDbm - val) / (10.0 * pathLossN);
    const dist = Math.pow(10.0, exp);
    return Math.round(Math.max(0.8, Math.min(25.0, dist)) * 10) / 10;
  } catch {
    return 3.5;
  }
}

/* A PEER WITH NO NAME OF ITS OWN (ROAD-3681). Most peers advertise no name,
   and the map called 60 of them "Bluetooth Device". It says what the Icons
   view groups them by instead: the first service it advertises that
   Plugin-BLUETOOTH named ("0x180d Heart Rate", a member UUID's company), then
   the ManufacturerData company, then the MAC-prefix maker, then its address. */
function bluetoothCompany(bt) {
  return String(bt.manufacturer || '').replace(/\s*\(0x[0-9a-f]{4}\)$/i, '').trim() || String(bt.oui_vendor || '').trim();
}
function bluetoothLabel(bt) {
  if (bt.name) return bt.name;
  const service = String(bt.services || '').split(' · ')
    .map(s => (s.trim().match(/^0x[0-9a-f]{4}\s+(\S.*)$/i) || [])[1]).find(Boolean);
  return service || bluetoothCompany(bt) || bt.address || 'Bluetooth device';
}

// Layout positioning for Bluetooth devices in local CAD room coordinates
function calculateBluetoothLayout(bluetoothDevices = []) {
  return (bluetoothDevices || []).map((bt, idx) => {
    let rssi = bt.rssi != null ? Number(bt.rssi) : null;
    if (rssi === null || isNaN(rssi)) {
      if (bt.connected) rssi = -55.0;
      else if (bt.paired) rssi = -68.0;
      else rssi = -76.0;
    }
    const distM = rssiToBtDistanceM(rssi);

    let hash = 0;
    const str = bt.address || bt.name || `bt-${idx}`;
    for (let i = 0; i < str.length; i++) hash = (hash * 31 + str.charCodeAt(i)) & 0xffffffff;
    const baseAngle = Math.abs(hash % 360);
    const angleRad = (((baseAngle + (idx * 45.0)) % 360.0) * Math.PI) / 180.0;

    const locX = Math.round(distM * Math.sin(angleRad) * 10) / 10;
    const locY = Math.round(distM * Math.cos(angleRad) * 10) / 10;

    let iconSymbol = '🦷';
    const kind = (bt.icon || '').toLowerCase();
    if (kind.includes('audio') || kind.includes('headset') || kind.includes('headphone') || kind.includes('card')) iconSymbol = '🎧';
    else if (kind.includes('mouse') || kind.includes('input')) iconSymbol = '🖱️';
    else if (kind.includes('phone')) iconSymbol = '📱';
    else if (kind.includes('computer')) iconSymbol = '💻';

    return {
      name: bluetoothLabel(bt),
      address: bt.address || '',
      manufacturer: bluetoothCompany(bt) || 'Unknown',
      icon: bt.icon || 'bluetooth',
      iconSymbol,
      paired: Boolean(bt.paired),
      connected: Boolean(bt.connected),
      adapter: bt.adapter || 'hci0',
      rssi,
      distM,
      locX,
      locY
    };
  });
}

// Coordinate projection from CAD/Local meters to WGS84 GeoJSON [lon, lat]
// Heading is standard compass heading in degrees (clockwise from North, 0 = North, 90 = East)
/**
 * LABELS AFTER THE DOTS (ROAD-3661). Names drawn where their dots are
 * overprint each other: APs with near-equal signal sit on almost the same ring
 * angle, and Bluetooth peers at one estimated distance stack into a smear.
 * Each label is laid out in turn, in the order given: it starts at its
 * preferred spot and is nudged to the nearest free slot — down one step, up
 * one step, down two, … — never past the canvas's top or bottom edge, until
 * its box clears every box already placed. When its whole column is taken (a
 * crowded bench: sixty labels on one ring), the same search runs one label
 * width to the right, then to the left, and so on, inside the canvas. A
 * label that moved is marked so the caller draws a leader line to its dot.
 *
 * labels: [{ x, y, w, h }] — preferred top-left and size (CSS px).
 * opts: { width, height, step }. Returns [{ x, y, w, h, moved }] in order.
 * Pure: no canvas.
 */
function layoutLabels(labels, opts = {}) {
  const step = opts.step || 4;
  const width = opts.width || Infinity;
  const height = opts.height || Infinity;
  // Boxes no label may cover — the legend drawn over the canvas (ROAD-3681).
  const placed = (opts.avoid || []).map(b => ({ x: b.x, y: b.y, w: b.w, h: b.h }));
  const hits = (b) => placed.some(p => b.x < p.x + p.w && p.x < b.x + b.w && b.y < p.y + p.h && p.y < b.y + b.h);
  const fits = (v, size, max) => v >= 0 && v + size <= max;
  const free = (x, y0, l) => {
    for (let i = 0; ; i++) {
      const down = y0 + i * step, up = y0 - i * step;
      if (!fits(down, l.h, height) && !fits(up, l.h, height)) return null;
      for (const y of i ? [down, up] : [down]) {
        const b = { x, y, w: l.w, h: l.h };
        if (fits(y, l.h, height) && !hits(b)) return b;
      }
    }
  };
  return labels.map(l => {
    const y0 = Math.max(0, Math.min(l.y, height - l.h));
    const x0 = Math.max(0, Math.min(l.x, width - l.w));
    let box = null;
    for (let k = 0; !box && k < 40; k++) {
      const xs = k ? [x0 + k * (l.w + 6), x0 - k * (l.w + 6)] : [x0];
      if (k && xs.every(x => !fits(x, l.w, width))) break;
      for (const x of xs) if (!box && fits(x, l.w, width)) box = free(x, y0, l);
    }
    box = box || { x: x0, y: y0, w: l.w, h: l.h };
    box.moved = box.x !== l.x || box.y !== l.y;
    placed.push(box);
    return box;
  });
}

function projectLocalToGeo(localX, localY, anchorLat, anchorLon, headingDeg = 0.0) {
  const rad = (headingDeg * Math.PI) / 180.0;
  const cosH = Math.cos(rad);
  const sinH = Math.sin(rad);

  const rotX = localX * cosH + localY * sinH;
  const rotY = -localX * sinH + localY * cosH;

  const metersPerDegLat = 111320.0;
  const metersPerDegLon = 111320.0 * Math.cos((anchorLat * Math.PI) / 180.0);

  const lat = anchorLat + (rotY / metersPerDegLat);
  const lon = anchorLon + (rotX / metersPerDegLon);

  return [Math.round(lon * 1e7) / 1e7, Math.round(lat * 1e7) / 1e7];
}

// 2D Segment-to-segment intersection for RF ray-casting through CAD walls
function rayIntersectsSegment(ax, ay, bx, by, cx, cy, dx, dy) {
  const rx = bx - ax;
  const ry = by - ay;
  const sx = dx - cx;
  const sy = dy - cy;
  const denom = rx * sy - ry * sx;

  if (Math.abs(denom) < 1e-9) return false;

  const t = ((cx - ax) * sy - (cy - ay) * sx) / denom;
  const u = ((cx - ax) * ry - (cy - ay) * rx) / denom;

  return t >= 0.001 && t <= 0.999 && u >= 0.001 && u <= 0.999;
}

// Standard default CAD room geometry (Audio Lab + Interior partition)
function getDefaultCadGeometry(roomW = 10.0, roomH = 8.0) {
  return {
    units: 'm',
    walls: [
      { edgeId: 1, a: [0.0, 0.0], b: [roomW, 0.0], layerId: 'Exterior-Wall', attenuation_db: 9.0 },
      { edgeId: 2, a: [roomW, 0.0], b: [roomW, roomH], layerId: 'Exterior-Wall', attenuation_db: 9.0 },
      { edgeId: 3, a: [roomW, roomH], b: [0.0, roomH], layerId: 'Exterior-Wall', attenuation_db: 9.0 },
      { edgeId: 4, a: [0.0, roomH], b: [0.0, 0.0], layerId: 'Exterior-Wall', attenuation_db: 9.0 },
      { edgeId: 5, a: [roomW * 0.5, 0.0], b: [roomW * 0.5, roomH * 0.65], layerId: 'Interior-Partition', attenuation_db: 4.5 }
    ],
    rooms: [
      {
        id: 1,
        layerId: '0',
        name: 'Audio Lab & Control Room',
        points: [[0.0, 0.0], [roomW, 0.0], [roomW, roomH], [0.0, roomH]],
        kind: 'loop'
      }
    ]
  };
}

// Calculate RF signal matrix over room area taking into account CAD walls
function calculateRfGrid(cadGeometry, networks, options = {}) {
  const {
    anchorLat = 43.6532,
    anchorLon = -79.3832,
    headingDeg = 0.0,
    gridStepM = 0.6,
    defaultWaf = 4.0
  } = options;

  const unitFactor = METRES_PER_UNIT[cadGeometry?.units || 'm'] || 1.0;

  // Normalize CAD walls to meters
  const wallsM = (cadGeometry?.walls || []).map(w => ({
    edgeId: w.edgeId,
    layerId: w.layerId || 'Wall',
    attenuationDb: w.attenuation_db != null ? w.attenuation_db : defaultWaf,
    a: [w.a[0] * unitFactor, w.a[1] * unitFactor],
    b: [w.b[0] * unitFactor, w.b[1] * unitFactor]
  }));

  // Position APs in local coordinates (meters from observer)
  const apList = (networks || []).map((ap, idx) => {
    const sigPct = ap.signal_pct ?? 50;
    const dbm = ap.signal_dbm != null ? ap.signal_dbm : signalPctToDbm(sigPct);
    const distM = ap.estimated_distance_meters != null ? ap.estimated_distance_meters : rssiToDistanceM(dbm);

    let chNum = parseInt(ap.channel, 10);
    if (isNaN(chNum)) chNum = 1;

    const baseAngle = (chNum * 30.0) % 360.0;
    const stagger = ((idx % 3) - 1) * 14.0;
    const angleRad = ((baseAngle + stagger) * Math.PI) / 180.0;

    const locX = distM * Math.sin(angleRad);
    const locY = distM * Math.cos(angleRad);

    const tx1m = dbm + 10.0 * 2.8 * Math.log10(Math.max(1.0, distM));

    return {
      ssid: ap.ssid,
      bssid: ap.bssid,
      channel: ap.channel,
      frequency: ap.frequency,
      signalPct: sigPct,
      signalDbm: dbm,
      distM,
      locX,
      locY,
      tx1m
    };
  });

  // Determine bounding box from CAD rooms
  let minX = 0;
  let maxX = 10;
  let minY = 0;
  let maxY = 8;

  const rooms = cadGeometry?.rooms || [];
  if (rooms.length > 0 && rooms[0].points?.length > 0) {
    const pts = rooms.flatMap(r => r.points || []);
    minX = Math.min(...pts.map(p => p[0] * unitFactor)) - 2.0;
    maxX = Math.max(...pts.map(p => p[0] * unitFactor)) + 2.0;
    minY = Math.min(...pts.map(p => p[1] * unitFactor)) - 2.0;
    maxY = Math.max(...pts.map(p => p[1] * unitFactor)) + 2.0;
  }

  const cells = [];
  const headingRad = (headingDeg * Math.PI) / 180.0;
  const cosH = Math.cos(-headingRad);
  const sinH = Math.sin(-headingRad);

  for (let gx = minX; gx < maxX; gx += gridStepM) {
    for (let gy = minY; gy < maxY; gy += gridStepM) {
      const cx = gx + gridStepM * 0.5;
      const cy = gy + gridStepM * 0.5;

      let bestPower = -120.0;
      let bestAp = null;
      let bestWallLoss = 0.0;

      for (const ap of apList) {
        // Rotate AP into CAD local orientation
        let apX = ap.locX;
        let apY = ap.locY;
        if (headingDeg !== 0.0) {
          apX = ap.locX * cosH - ap.locY * sinH;
          apY = ap.locX * sinH + ap.locY * cosH;
        }

        const dx = cx - apX;
        const dy = cy - apY;
        const dist = Math.max(1.0, Math.sqrt(dx * dx + dy * dy));

        let wallLoss = 0.0;
        for (const wall of wallsM) {
          if (rayIntersectsSegment(apX, apY, cx, cy, wall.a[0], wall.a[1], wall.b[0], wall.b[1])) {
            wallLoss += wall.attenuationDb;
          }
        }

        const pl = 10.0 * 2.8 * Math.log10(dist);
        const pRx = ap.tx1m - pl - wallLoss;

        if (pRx > bestPower) {
          bestPower = pRx;
          bestAp = ap.ssid;
          bestWallLoss = wallLoss;
        }
      }

      bestPower = Math.round(bestPower * 10) / 10;
      const geoCenter = projectLocalToGeo(cx, cy, anchorLat, anchorLon, headingDeg);

      cells.push({
        localX: cx,
        localY: cy,
        geoLon: geoCenter[0],
        geoLat: geoCenter[1],
        widthM: gridStepM,
        signalDbm: bestPower,
        dominantAp: bestAp,
        wallLossDb: Math.round(bestWallLoss * 10) / 10,
        color: dbmToColor(bestPower)
      });
    }
  }

  return { cells, wallsM, apList, minX, maxX, minY, maxY };
}

// Generate complete GeoJSON FeatureCollection
function buildGeoJson(cadGeometry, networks, options = {}) {
  const {
    anchorLat = 43.6532,
    anchorLon = -79.3832,
    headingDeg = 0.0,
    gridStepM = 0.8,
    defaultWaf = 4.0,
    includeHeatmap = true
  } = options;

  const features = [];

  // 1. Observer Station
  features.append = (f) => features.push(f);
  features.append({
    type: 'Feature',
    geometry: { type: 'Point', coordinates: [anchorLon, anchorLat] },
    properties: {
      name: 'Observer Station',
      role: 'receiver',
      'marker-color': '#d97757',
      'marker-size': 'large',
      'marker-symbol': 'star'
    }
  });

  // 2. Wi-Fi Access Points
  const rfData = calculateRfGrid(cadGeometry, networks, {
    anchorLat,
    anchorLon,
    headingDeg,
    gridStepM,
    defaultWaf
  });

  rfData.apList.forEach(ap => {
    const geo = projectLocalToGeo(ap.locX, ap.locY, anchorLat, anchorLon, 0.0);
    features.append({
      type: 'Feature',
      geometry: { type: 'Point', coordinates: geo },
      properties: {
        ssid: ap.ssid,
        bssid: ap.bssid,
        channel: ap.channel,
        frequency: ap.frequency,
        signal_pct: ap.signalPct,
        signal_dbm: ap.signalDbm,
        distance_meters: ap.distM,
        'marker-color': dbmToColor(ap.signalDbm),
        title: `${ap.ssid} (${ap.signalPct}% · ${ap.signalDbm} dBm)`
      }
    });
  });

  // 3. CAD Walls
  rfData.wallsM.forEach(w => {
    const aGeo = projectLocalToGeo(w.a[0], w.a[1], anchorLat, anchorLon, headingDeg);
    const bGeo = projectLocalToGeo(w.b[0], w.b[1], anchorLat, anchorLon, headingDeg);
    features.append({
      type: 'Feature',
      geometry: { type: 'LineString', coordinates: [aGeo, bGeo] },
      properties: {
        name: `CAD Wall ${w.edgeId} (${w.layerId})`,
        layer: w.layerId,
        attenuation_db: w.attenuationDb,
        stroke: w.layerId.includes('Interior') ? '#f87171' : '#e2e8f0',
        'stroke-width': 2.5
      }
    });
  });

  // 4. CAD Rooms
  const unitFactor = METRES_PER_UNIT[cadGeometry?.units || 'm'] || 1.0;
  (cadGeometry?.rooms || []).forEach(room => {
    const pts = (room.points || []).map(p =>
      projectLocalToGeo(p[0] * unitFactor, p[1] * unitFactor, anchorLat, anchorLon, headingDeg)
    );
    if (pts.length > 0) {
      if (pts[0][0] !== pts[pts.length - 1][0] || pts[0][1] !== pts[pts.length - 1][1]) {
        pts.push(pts[0]);
      }
      features.append({
        type: 'Feature',
        geometry: { type: 'Polygon', coordinates: [pts] },
        properties: {
          name: room.name || `Room ${room.id}`,
          layer: room.layerId,
          stroke: '#38bdf8',
          'stroke-width': 2.0,
          fill: '#0284c7',
          'fill-opacity': 0.1
        }
      });
    }
  });

  // 5. Heatmap Cells
  if (includeHeatmap && options.filterMode !== 'bluetooth') {
    const step = gridStepM;
    rfData.cells.forEach(cell => {
      const gx = cell.localX - step * 0.5;
      const gy = cell.localY - step * 0.5;
      const c1 = projectLocalToGeo(gx, gy, anchorLat, anchorLon, headingDeg);
      const c2 = projectLocalToGeo(gx + step, gy, anchorLat, anchorLon, headingDeg);
      const c3 = projectLocalToGeo(gx + step, gy + step, anchorLat, anchorLon, headingDeg);
      const c4 = projectLocalToGeo(gx + step, gy + step, anchorLat, anchorLon, headingDeg);

      features.append({
        type: 'Feature',
        geometry: { type: 'Polygon', coordinates: [[c1, c2, c3, c4, c1]] },
        properties: {
          signal_dbm: cell.signalDbm,
          dominant_ap: cell.dominantAp,
          wall_loss_db: cell.wallLossDb,
          fill: cell.color,
          'fill-opacity': 0.45,
          'stroke-width': 0
        }
      });
    });
  }

  // 6. Bluetooth Devices
  if (options.filterMode !== 'wifi') {
    const btList = calculateBluetoothLayout(options.bluetoothDevices || []);
    btList.forEach(bt => {
      const geo = projectLocalToGeo(bt.locX, bt.locY, anchorLat, anchorLon, headingDeg);
      features.append({
        type: 'Feature',
        geometry: { type: 'Point', coordinates: geo },
        properties: {
          role: 'bluetooth_peer',
          name: bt.name,
          address: bt.address,
          manufacturer: bt.manufacturer,
          icon: bt.icon,
          paired: bt.paired,
          connected: bt.connected,
          rssi: bt.rssi,
          distance_meters: bt.distM,
          'marker-color': bt.connected ? '#00e5ff' : '#2563eb',
          'marker-symbol': 'bluetooth',
          title: `${bt.name} (${bt.connected ? 'Connected' : bt.paired ? 'Paired' : 'Heard'} · ${bt.distM}m)`
        }
      });
    });
  }

  return {
    type: 'FeatureCollection',
    name: 'APK.audio Wi-Fi & Bluetooth Heatmap & CAD Room Map',
    features
  };
}

// Mount the interactive Heatmap studio into a DOM container
function mountCadHeatmapOverlay(containerEl, options = {}) {
  let state = {
    anchorLat: options.anchorLat ?? 43.6532,
    anchorLon: options.anchorLon ?? -79.3832,
    headingDeg: options.headingDeg ?? 15.0,
    wafDb: options.wafDb ?? 4.0,
    gridStepM: options.gridStepM ?? 0.6,
    showHeatmap: true,
    showRays: false,
    selectedAp: null,
    filterMode: options.filterMode || 'all', // 'all', 'wifi', 'bluetooth'
    cadGeometry: options.cadGeometry || getDefaultCadGeometry(),
    networks: options.networks || [],
    bluetoothDevices: options.bluetoothDevices || []
  };

  containerEl.innerHTML = `
    <div class="rf-heatmap-panel" style="display:flex; flex-direction:column; gap:12px; background:var(--surface,#1a1a24); border:1px solid var(--border,#333); border-radius:8px; padding:16px;">
      <div style="display:flex; justify-content:space-between; align-items:center; flex-wrap:wrap; gap:10px;">
        <div style="display:flex; align-items:center; gap:8px;">
          <span style="font-size:18px;">🛰️</span>
          <strong style="color:var(--ink,#fff); font-size:15px;">CAD Room Placement & RF Signal Heatmap</strong>
          <span id="rf-cad-status" style="font-size:11px; padding:2px 6px; border-radius:4px; background:#1e293b; color:#94a3b8;">Standalone CAD Room</span>
        </div>
        <div style="display:flex; gap:8px; align-items:center; flex-wrap:wrap;">
          <div style="display:flex; gap:4px; background:rgba(0,0,0,0.4); padding:2px 4px; border-radius:6px; border:1px solid #333;" id="rf-mode-toggle-group">
            <button id="rf-btn-mode-all" style="padding:4px 8px; font-size:11px; font-weight:600; border-radius:4px; border:none; cursor:pointer; background:${state.filterMode === 'all' ? 'var(--orange, #ff9000)' : 'transparent'}; color:${state.filterMode === 'all' ? '#000' : '#aaa'};">🌐 All Wireless</button>
            <button id="rf-btn-mode-wifi" style="padding:4px 8px; font-size:11px; font-weight:600; border-radius:4px; border:none; cursor:pointer; background:${state.filterMode === 'wifi' ? 'var(--orange, #ff9000)' : 'transparent'}; color:${state.filterMode === 'wifi' ? '#000' : '#aaa'};">📶 Wi-Fi Heatmap</button>
            <button id="rf-btn-mode-bt" style="padding:4px 8px; font-size:11px; font-weight:600; border-radius:4px; border:none; cursor:pointer; background:${state.filterMode === 'bluetooth' ? 'var(--orange, #ff9000)' : 'transparent'}; color:${state.filterMode === 'bluetooth' ? '#000' : '#aaa'};">🦷 Bluetooth Map</button>
          </div>
          <button id="rf-btn-sync-cad" class="action-btn" style="padding:4px 10px; font-size:12px; background:var(--accent,#d97757); color:#fff; border:none; border-radius:4px; cursor:pointer;">🔗 Sync CAD.Like.audio</button>
          <button id="rf-btn-export-geojson" class="action-btn" style="padding:4px 10px; font-size:12px; background:#0284c7; color:#fff; border:none; border-radius:4px; cursor:pointer;">⬇️ Export GeoJSON Map</button>
        </div>
      </div>

      <!-- Controls row -->
      <div style="display:grid; grid-template-columns: repeat(auto-fit, minmax(140px, 1fr)); gap:10px; font-size:12px; color:var(--ink-dim,#aaa);">
        <label>Anchor Latitude:
          <input type="number" step="0.0001" id="rf-in-lat" value="${state.anchorLat}" style="width:100%; background:#111; color:#eee; border:1px solid #444; border-radius:4px; padding:4px;" />
        </label>
        <label>Anchor Longitude:
          <input type="number" step="0.0001" id="rf-in-lon" value="${state.anchorLon}" style="width:100%; background:#111; color:#eee; border:1px solid #444; border-radius:4px; padding:4px;" />
        </label>
        <label>Room Heading: <span id="rf-txt-heading">${state.headingDeg}°</span>
          <input type="range" id="rf-range-heading" min="0" max="360" value="${state.headingDeg}" style="width:100%;" />
        </label>
        <label>Wall Attenuation: <span id="rf-txt-waf">${state.wafDb} dB</span>
          <input type="range" id="rf-range-waf" min="1" max="15" step="0.5" value="${state.wafDb}" style="width:100%;" />
        </label>
        <label style="display:flex; align-items:center; gap:6px; cursor:pointer; margin-top:16px;">
          <input type="checkbox" id="rf-chk-heatmap" ${state.showHeatmap ? 'checked' : ''} />
          <span>Show RF Heatmap</span>
        </label>
      </div>

      <!-- Canvas Viewport -->
      <div style="position:relative; width:100%; height:460px; background:#0b0d13; border:1px solid #222; border-radius:6px; overflow:hidden;">
        <canvas id="rf-canvas" width="800" height="460" style="width:100%; height:100%; display:block; cursor:crosshair;"></canvas>
        <div id="rf-tooltip" style="display:none; position:absolute; pointer-events:none; background:rgba(15,23,42,0.95); border:1px solid #38bdf8; border-radius:6px; padding:8px 12px; font-size:11px; color:#fff; z-index:10; box-shadow:0 4px 12px rgba(0,0,0,0.5); max-width:280px;"></div>
        <div id="rf-legend" style="position:absolute; bottom:8px; right:8px; display:flex; gap:12px; font-size:11px; color:#aaa; background:rgba(0,0,0,0.7); padding:4px 8px; border-radius:4px;">
          <span>🟢 &gt;-55dBm (Strong)</span>
          <span>🔵 -67dBm (Good)</span>
          <span>🟡 -75dBm (Fair)</span>
          <span>🔴 &lt;-75dBm (Shadow)</span>
          <span style="color:#38bdf8;">🦷 Bluetooth</span>
        </div>
      </div>
    </div>
  `;

  const canvas = containerEl.querySelector('#rf-canvas');
  const tooltip = containerEl.querySelector('#rf-tooltip');
  const ctx = canvas.getContext('2d');

  let currentApList = [];
  let currentBtList = [];
  // The label boxes the last render laid out (labelBoxes(), for checks).
  let lastLabelBoxes = [];

  function updateModeButtons() {
    const btnAll = containerEl.querySelector('#rf-btn-mode-all');
    const btnWifi = containerEl.querySelector('#rf-btn-mode-wifi');
    const btnBt = containerEl.querySelector('#rf-btn-mode-bt');
    if (!btnAll || !btnWifi || !btnBt) return;

    btnAll.style.background = state.filterMode === 'all' ? 'var(--orange, #ff9000)' : 'transparent';
    btnAll.style.color = state.filterMode === 'all' ? '#000' : '#aaa';
    btnWifi.style.background = state.filterMode === 'wifi' ? 'var(--orange, #ff9000)' : 'transparent';
    btnWifi.style.color = state.filterMode === 'wifi' ? '#000' : '#aaa';
    btnBt.style.background = state.filterMode === 'bluetooth' ? 'var(--orange, #ff9000)' : 'transparent';
    btnBt.style.color = state.filterMode === 'bluetooth' ? '#000' : '#aaa';
  }

  /* SHARP AT ANY SIZE (owner, 2026-11-07: "why so low res?"). The canvas was
     a fixed 800×460 bitmap stretched by CSS to the full width of the page —
     two to three times over on a wide or HiDPI screen, so every ring, label
     and dot came out blurred. Its bitmap now matches the size it is drawn at,
     times the device pixel ratio, and everything below draws in CSS pixels. */
  function fitCanvas() {
    const cssW = canvas.clientWidth || 800;
    const cssH = canvas.clientHeight || 460;
    const dpr = (typeof window !== 'undefined' && window.devicePixelRatio) || 1;
    const w = Math.round(cssW * dpr);
    const h = Math.round(cssH * dpr);
    if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    return { width: cssW, height: cssH };
  }

  function render() {
    const { width, height } = fitCanvas();
    ctx.clearRect(0, 0, width, height);

    const rfData = calculateRfGrid(state.cadGeometry, state.networks, {
      anchorLat: state.anchorLat,
      anchorLon: state.anchorLon,
      headingDeg: state.headingDeg,
      gridStepM: state.gridStepM,
      defaultWaf: state.wafDb
    });

    currentApList = rfData.apList;
    currentBtList = calculateBluetoothLayout(state.bluetoothDevices);

    const scale = 14.0; // pixels per meter
    const originX = width * 0.5;
    const originY = height * 0.55;

    // Draw range rings
    [3.5, 8.0, 16.0, 24.0].forEach(r => {
      ctx.beginPath();
      ctx.arc(originX, originY, r * scale, 0, Math.PI * 2);
      ctx.strokeStyle = 'rgba(255,255,255,0.08)';
      ctx.lineWidth = 1;
      ctx.stroke();

      ctx.fillStyle = 'rgba(255,255,255,0.2)';
      ctx.font = '10px sans-serif';
      ctx.fillText(`${r}m`, originX + r * scale + 2, originY - 2);
    });

    // Draw Heatmap grid cells (Wi-Fi)
    /* One pixel per grid cell on a small canvas, then drawn up to size with
       smoothing on: the field shades between cells instead of standing as a
       wall of 8-pixel squares. The numbers are the same cells as before. */
    if (state.showHeatmap && state.filterMode !== 'bluetooth' && rfData.cells.length) {
      const step = state.gridStepM;
      const nx = Math.max(1, Math.round((rfData.maxX - rfData.minX) / step + 0.5));
      const ny = Math.max(1, Math.round((rfData.maxY - rfData.minY) / step + 0.5));
      const field = document.createElement('canvas');
      field.width = nx;
      field.height = ny;
      const fx = field.getContext('2d');
      rfData.cells.forEach(cell => {
        const ix = Math.round((cell.localX - step * 0.5 - rfData.minX) / step);
        const iy = ny - 1 - Math.round((cell.localY - step * 0.5 - rfData.minY) / step);
        fx.fillStyle = cell.color;
        fx.fillRect(ix, iy, 1, 1);
      });
      ctx.save();
      ctx.globalAlpha = 0.4;
      ctx.imageSmoothingEnabled = true;
      ctx.imageSmoothingQuality = 'high';
      ctx.drawImage(field,
        originX + rfData.minX * scale, originY - (rfData.minY + ny * step) * scale,
        nx * step * scale, ny * step * scale);
      ctx.restore();
    }

    // Draw CAD Room Polygon
    const rad = (state.headingDeg * Math.PI) / 180.0;
    const cosH = Math.cos(rad);
    const sinH = Math.sin(rad);

    const unitFactor = METRES_PER_UNIT[state.cadGeometry?.units || 'm'] || 1.0;
    (state.cadGeometry?.rooms || []).forEach(room => {
      ctx.beginPath();
      (room.points || []).forEach((pt, i) => {
        const mx = pt[0] * unitFactor;
        const my = pt[1] * unitFactor;
        const rx = mx * cosH - my * sinH;
        const ry = mx * sinH + my * cosH;
        const sx = originX + rx * scale;
        const sy = originY - ry * scale;
        if (i === 0) ctx.moveTo(sx, sy);
        else ctx.lineTo(sx, sy);
      });
      ctx.closePath();
      ctx.fillStyle = 'rgba(2, 132, 199, 0.12)';
      ctx.fill();
      ctx.strokeStyle = '#38bdf8';
      ctx.lineWidth = 2;
      ctx.stroke();
    });

    // Draw CAD Walls
    rfData.wallsM.forEach(w => {
      const ax = w.a[0] * cosH - w.a[1] * sinH;
      const ay = w.a[0] * sinH + w.a[1] * cosH;
      const bx = w.b[0] * cosH - w.b[1] * sinH;
      const by = w.b[0] * sinH + w.b[1] * cosH;

      ctx.beginPath();
      ctx.moveTo(originX + ax * scale, originY - ay * scale);
      ctx.lineTo(originX + bx * scale, originY - by * scale);
      ctx.strokeStyle = w.layerId.includes('Interior') ? '#f87171' : '#f1f5f9';
      ctx.lineWidth = w.layerId.includes('Interior') ? 3 : 4;
      ctx.stroke();
    });

    // Draw Observer Station at center
    ctx.beginPath();
    ctx.arc(originX, originY, 6, 0, Math.PI * 2);
    ctx.fillStyle = '#d97757';
    ctx.fill();
    ctx.strokeStyle = '#fff';
    ctx.lineWidth = 2;
    ctx.stroke();

    // Labels are drawn after every dot, laid out so none overprints (ROAD-3661).
    const labels = [{ dotX: originX, dotY: originY, x: originX + 10, lines: [
      { text: 'Station (Observer)', font: 'bold 11px sans-serif', color: '#fff' },
    ] }];

    // Draw Wi-Fi APs
    if (state.filterMode !== 'bluetooth') {
      rfData.apList.forEach(ap => {
        const sx = originX + ap.locX * scale;
        const sy = originY - ap.locY * scale;

        ctx.beginPath();
        ctx.arc(sx, sy, 5, 0, Math.PI * 2);
        ctx.fillStyle = dbmToColor(ap.signalDbm);
        ctx.fill();
        ctx.strokeStyle = '#fff';
        ctx.lineWidth = 1.5;
        ctx.stroke();

        labels.push({ dotX: sx, dotY: sy, x: sx + 8, lines: [
          { text: `📶 ${ap.ssid || 'AP'} (${ap.signalPct}%)`, font: '10px monospace', color: '#cbd5e1' },
        ] });
      });
    }

    // Draw Bluetooth Devices
    if (state.filterMode !== 'wifi') {
      currentBtList.forEach(bt => {
        const bx = originX + bt.locX * scale;
        const by = originY - bt.locY * scale;

        // Proximity line to station
        ctx.beginPath();
        ctx.moveTo(originX, originY);
        ctx.lineTo(bx, by);
        ctx.setLineDash(bt.connected ? [4, 4] : [2, 6]);
        ctx.strokeStyle = bt.connected ? 'rgba(0, 229, 255, 0.5)' : 'rgba(100, 150, 255, 0.2)';
        ctx.lineWidth = bt.connected ? 1.5 : 1;
        ctx.stroke();
        ctx.setLineDash([]);

        // Bluetooth marker dot
        ctx.beginPath();
        ctx.arc(bx, by, bt.connected ? 7 : 5, 0, Math.PI * 2);
        ctx.fillStyle = bt.connected ? '#0284c7' : '#1e3a8a';
        ctx.fill();
        ctx.strokeStyle = bt.connected ? '#00e5ff' : '#60a5fa';
        ctx.lineWidth = bt.connected ? 2.5 : 1.5;
        ctx.stroke();

        // Label, then the distance & status subtitle — laid out below.
        labels.push({ dotX: bx, dotY: by, x: bx + 9, lines: [
          { text: `${bt.iconSymbol} ${bt.name || bt.address}`, font: bt.connected ? 'bold 11px sans-serif' : '10px sans-serif', color: bt.connected ? '#00e5ff' : '#93c5fd' },
          { text: `${bt.distM}m · ${bt.connected ? 'Connected' : bt.paired ? 'Paired' : 'Heard'}`, font: '9px monospace', color: '#64748b' },
        ] });
      });
    }

    drawLabels(labels, width, height);
  }

  /* Every label once all dots are down (ROAD-3661): measured, laid out by
     layoutLabels so no two boxes overlap, a leader line drawn from a moved
     label back to its dot. A line is 11 px tall; text sits on its baseline. */
  function drawLabels(labels, width, height) {
    const LINE = 11;
    const boxes = labels.map(l => {
      let w = 0;
      for (const line of l.lines) { ctx.font = line.font; w = Math.max(w, ctx.measureText(line.text).width); }
      return { x: l.x, y: l.dotY - 7, w: Math.ceil(w) + 2, h: l.lines.length * LINE + 1 };
    });
    // The legend sits over the canvas's bottom-right corner: no label under it.
    const avoid = [];
    const legend = containerEl.querySelector('#rf-legend');
    if (legend && legend.getBoundingClientRect && canvas.getBoundingClientRect) {
      const lr = legend.getBoundingClientRect(), cr = canvas.getBoundingClientRect();
      if (lr.width && lr.height) avoid.push({ x: lr.left - cr.left - 2, y: lr.top - cr.top - 2, w: lr.width + 4, h: lr.height + 4 });
    }
    const laid = layoutLabels(boxes, { width, height, avoid });
    lastLabelBoxes = laid;
    laid.forEach((b, i) => {
      const l = labels[i];
      if (b.moved) {
        ctx.beginPath();
        ctx.moveTo(l.dotX, l.dotY);
        ctx.lineTo(b.x < l.dotX ? b.x + b.w : b.x - 1, b.y + LINE / 2);
        ctx.strokeStyle = 'rgba(148, 163, 184, 0.55)';
        ctx.lineWidth = 1;
        ctx.stroke();
      }
      l.lines.forEach((line, j) => {
        ctx.font = line.font;
        ctx.fillStyle = line.color;
        ctx.fillText(line.text, b.x, b.y + (j + 1) * LINE - 2);
      });
    });
  }

  // Bind controls
  const inLat = containerEl.querySelector('#rf-in-lat');
  const inLon = containerEl.querySelector('#rf-in-lon');
  const rangeHeading = containerEl.querySelector('#rf-range-heading');
  const txtHeading = containerEl.querySelector('#rf-txt-heading');
  const rangeWaf = containerEl.querySelector('#rf-range-waf');
  const txtWaf = containerEl.querySelector('#rf-txt-waf');
  const chkHeatmap = containerEl.querySelector('#rf-chk-heatmap');
  const btnExport = containerEl.querySelector('#rf-btn-export-geojson');
  const btnSyncCad = containerEl.querySelector('#rf-btn-sync-cad');
  const cadStatus = containerEl.querySelector('#rf-cad-status');

  const btnModeAll = containerEl.querySelector('#rf-btn-mode-all');
  const btnModeWifi = containerEl.querySelector('#rf-btn-mode-wifi');
  const btnModeBt = containerEl.querySelector('#rf-btn-mode-bt');

  function setFilterMode(mode) {
    state.filterMode = mode;
    updateModeButtons();
    render();
  }

  if (btnModeAll) btnModeAll.addEventListener('click', () => setFilterMode('all'));
  if (btnModeWifi) btnModeWifi.addEventListener('click', () => setFilterMode('wifi'));
  if (btnModeBt) btnModeBt.addEventListener('click', () => setFilterMode('bluetooth'));

  inLat.addEventListener('change', () => { state.anchorLat = parseFloat(inLat.value) || 0; render(); });
  inLon.addEventListener('change', () => { state.anchorLon = parseFloat(inLon.value) || 0; render(); });
  rangeHeading.addEventListener('input', () => {
    state.headingDeg = parseFloat(rangeHeading.value) || 0;
    txtHeading.textContent = `${state.headingDeg}°`;
    render();
  });
  rangeWaf.addEventListener('input', () => {
    state.wafDb = parseFloat(rangeWaf.value) || 4.0;
    txtWaf.textContent = `${state.wafDb} dB`;
    render();
  });
  chkHeatmap.addEventListener('change', () => {
    state.showHeatmap = chkHeatmap.checked;
    render();
  });

  // Export GeoJSON download
  btnExport.addEventListener('click', () => {
    const geoJson = buildGeoJson(state.cadGeometry, state.networks, {
      anchorLat: state.anchorLat,
      anchorLon: state.anchorLon,
      headingDeg: state.headingDeg,
      defaultWaf: state.wafDb,
      includeHeatmap: state.showHeatmap,
      filterMode: state.filterMode,
      bluetoothDevices: state.bluetoothDevices
    });

    const blob = new Blob([JSON.stringify(geoJson, null, 2)], { type: 'application/geo+json' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `wireless_map_${state.filterMode}.geojson`;
    document.body.appendChild(a);
    a.click();
    document.body.removeChild(a);
    URL.revokeObjectURL(url);
  });

  // CAD Host Bridge integration
  window.addEventListener('message', (e) => {
    if (!e.data || e.data.protocol !== CAD_HOST_PROTOCOL) return;
    if (e.data.type === 'ready' || e.data.type === 'geometry') {
      cadStatus.textContent = '● CAD Connected';
      cadStatus.style.background = '#065f46';
      cadStatus.style.color = '#6ee7b7';
      if (e.data.walls && e.data.rooms) {
        state.cadGeometry = {
          units: e.data.units || 'm',
          walls: e.data.walls,
          rooms: e.data.rooms
        };
        render();
      }
    }
  });

  btnSyncCad.addEventListener('click', () => {
    cadStatus.textContent = 'Requesting CAD...';
    window.postMessage({ protocol: CAD_HOST_PROTOCOL, type: 'hello' }, '*');
  });

  // Canvas Hover tooltip
  canvas.addEventListener('mousemove', (e) => {
    const rect = canvas.getBoundingClientRect();
    const mx = e.clientX - rect.left;
    const my = e.clientY - rect.top;

    const scale = 14.0;
    const originX = canvas.clientWidth * 0.5;
    const originY = canvas.clientHeight * 0.55;

    const localX = (mx - originX) / scale;
    const localY = (originY - my) / scale;

    // Check if hovering near Bluetooth device
    let hoveredBt = null;
    if (state.filterMode !== 'wifi') {
      hoveredBt = currentBtList.find(bt => {
        const dx = (originX + bt.locX * scale) - mx;
        const dy = (originY - bt.locY * scale) - my;
        return Math.sqrt(dx * dx + dy * dy) < 14;
      });
    }

    // Check if hovering near Wi-Fi AP
    let hoveredAp = null;
    if (state.filterMode !== 'bluetooth' && !hoveredBt) {
      hoveredAp = currentApList.find(ap => {
        const dx = (originX + ap.locX * scale) - mx;
        const dy = (originY - ap.locY * scale) - my;
        return Math.sqrt(dx * dx + dy * dy) < 14;
      });
    }

    tooltip.style.display = 'block';
    tooltip.style.left = `${Math.min(canvas.clientWidth - 250, mx + 14)}px`;
    tooltip.style.top = `${Math.min(canvas.clientHeight - 120, my + 14)}px`;

    if (hoveredBt) {
      tooltip.innerHTML = `
        <div style="font-weight:bold; color:#00e5ff; font-size:12px; margin-bottom:4px;">${hoveredBt.iconSymbol} ${hoveredBt.name}</div>
        <div><strong>Address:</strong> ${hoveredBt.address || 'Unknown'}</div>
        <div><strong>Company:</strong> ${hoveredBt.manufacturer}</div>
        <div><strong>Status:</strong> <span style="color:${hoveredBt.connected ? '#00e5ff' : '#94a3b8'};">${hoveredBt.connected ? 'Connected' : hoveredBt.paired ? 'Paired' : 'Heard'}</span></div>
        <div><strong>Est. Distance:</strong> ${hoveredBt.distM}m (RSSI: ${hoveredBt.rssi} dBm)</div>
      `;
    } else if (hoveredAp) {
      tooltip.innerHTML = `
        <div style="font-weight:bold; color:#f59e0b; font-size:12px; margin-bottom:4px;">📶 ${hoveredAp.ssid || 'Wi-Fi AP'}</div>
        <div><strong>BSSID:</strong> ${hoveredAp.bssid || 'Unknown'}</div>
        <div><strong>Signal:</strong> ${hoveredAp.signalPct}% (${hoveredAp.signalDbm} dBm)</div>
        <div><strong>Channel:</strong> ${hoveredAp.channel} (${hoveredAp.frequency})</div>
        <div><strong>Est. Distance:</strong> ${hoveredAp.distM}m</div>
      `;
    } else {
      const geo = projectLocalToGeo(localX, localY, state.anchorLat, state.anchorLon, state.headingDeg);
      tooltip.innerHTML = `
        <div><strong>Local:</strong> ${localX.toFixed(1)}m, ${localY.toFixed(1)}m</div>
        <div><strong>Geo:</strong> [${geo[0].toFixed(6)}, ${geo[1].toFixed(6)}]</div>
      `;
    }
  });

  canvas.addEventListener('mouseleave', () => {
    tooltip.style.display = 'none';
  });

  // A wider window, a sash or a zoom changes the size it is drawn at.
  if (typeof ResizeObserver !== 'undefined') new ResizeObserver(() => render()).observe(canvas);

  render();

  return {
    updateNetworks: (nets) => { state.networks = nets; render(); },
    updateBluetooth: (bts) => { state.bluetoothDevices = bts; render(); },
    setFilterMode,
    updateCadGeometry: (geom) => { state.cadGeometry = geom; render(); },
    labelBoxes: () => lastLabelBoxes.map(b => ({ ...b })),
    render
  };
}

if (typeof window !== 'undefined') {
  window.CadWifiHeatmap = {
    CAD_HOST_PROTOCOL,
    METRES_PER_UNIT,
    signalPctToDbm,
    rssiToDistanceM,
    rssiToBtDistanceM,
    calculateBluetoothLayout,
    bluetoothLabel,
    layoutLabels,
    dbmToColor,
    projectLocalToGeo,
    rayIntersectsSegment,
    getDefaultCadGeometry,
    calculateRfGrid,
    buildGeoJson,
    mountCadHeatmapOverlay
  };
  window.OS = window.OS || {};
  window.OS.CadWifiHeatmap = window.CadWifiHeatmap;
}

if (typeof module !== 'undefined' && module.exports) {
  module.exports = {
    CAD_HOST_PROTOCOL,
    METRES_PER_UNIT,
    signalPctToDbm,
    rssiToDistanceM,
    rssiToBtDistanceM,
    calculateBluetoothLayout,
    bluetoothLabel,
    dbmToColor,
    layoutLabels,
    projectLocalToGeo,
    rayIntersectsSegment,
    getDefaultCadGeometry,
    calculateRfGrid,
    buildGeoJson,
    mountCadHeatmapOverlay
  };
}
