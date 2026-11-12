// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.

/* The heatmap as a GeoJSON FeatureCollection. Split out of cad-wifi-heatmap.js
   (ROAD-3761). */

/* In a page these files are classic scripts sharing one global scope, loaded
   in order; under node (the tests) each is a module, so take the siblings'
   names onto the global the same way the page has them. */
if (typeof module !== 'undefined' && module.exports && typeof require === 'function') {
  Object.assign(globalThis, require('./cad-wifi-heatmap-rf.js'), require('./cad-wifi-heatmap-bluetooth.js'));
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

if (typeof module !== 'undefined' && module.exports) {
  module.exports = {
    buildGeoJson
  };
}
