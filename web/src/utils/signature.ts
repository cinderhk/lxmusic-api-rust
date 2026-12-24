import { hmac } from '@noble/hashes/hmac'
import { sha256 } from '@noble/hashes/sha2'
import { bytesToHex } from '@noble/hashes/utils'

// The LX mobile runtime has typed arrays but no TextEncoder. Its requests use
// ASCII keys, percent-encoded paths and an empty body.
function bytes(text: string) {
  // Copy host-encoded bytes into this realm so DataView can read them in lxserver's vm2.
  if (typeof TextEncoder !== 'undefined') return new Uint8Array(new TextEncoder().encode(text))
  return Uint8Array.from(text, (char) => char.charCodeAt(0))
}

export function randomHex(size: number) {
  return bytesToHex(crypto.getRandomValues(new Uint8Array(size)))
}

export function sign(key: string, method: string, path: string, nonce: string, body = '') {
  const timestamp = String(Math.floor(Date.now() / 1000))
  const hash = bytesToHex(sha256(bytes(body)))
  const message = ['LX1', method, path, timestamp, nonce, hash].join('\n')
  return {
    'X-LX-Timestamp': timestamp,
    'X-LX-Nonce': nonce,
    'X-LX-Signature': bytesToHex(hmac(sha256, bytes(key), bytes(message))),
  }
}
