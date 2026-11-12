// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.

/* The heatmap's Bluetooth maths: RSSI to distance, a peer's label and the layout
   of peers in the room. Split out of cad-wifi-heatmap.js (ROAD-3761). */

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

if (typeof module !== 'undefined' && module.exports) {
  module.exports = {
    rssiToBtDistanceM,
    bluetoothCompany,
    bluetoothLabel,
    calculateBluetoothLayout
  };
}
