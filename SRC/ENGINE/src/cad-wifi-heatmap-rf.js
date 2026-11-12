// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.

/* The Wi-Fi heatmap's RF maths: signal to dBm and distance, colour, the local to
   WGS84 projection, wall ray-casting, the default room and the RF grid. Split out
   of cad-wifi-heatmap.js (ROAD-3761). */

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

// Coordinate projection from CAD/Local meters to WGS84 GeoJSON [lon, lat]
// Heading is standard compass heading in degrees (clockwise from North, 0 = North, 90 = East)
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

if (typeof module !== 'undefined' && module.exports) {
  module.exports = {
    METRES_PER_UNIT,
    signalPctToDbm,
    rssiToDistanceM,
    dbmToColor,
    projectLocalToGeo,
    rayIntersectsSegment,
    getDefaultCadGeometry,
    calculateRfGrid
  };
}
