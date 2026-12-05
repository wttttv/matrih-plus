// scrcpy 3.1 sends Annex B H.264 access units with a 12-byte frame header.
function codecName(config) {
  for (let i = 0; i + 6 < config.length; i++) {
    if (
      config[i] === 0 &&
      config[i + 1] === 0 &&
      config[i + 2] === 1 &&
      (config[i + 3] & 31) === 7
    ) {
      return (
        'avc1.' +
        Array.from(config.subarray(i + 4, i + 7), (n) =>
          n.toString(16).padStart(2, '0'),
        ).join('')
      )
    }
  }
  throw new Error('H.264 configuration does not have SPS')
}

export function videoPlayer(canvas, onFrame, onError) {
  let config
  const decoder = new VideoDecoder({
    output(frame) {
      try {
        if (
          canvas.width !== frame.displayWidth ||
          canvas.height !== frame.displayHeight
        ) {
          canvas.width = frame.displayWidth
          canvas.height = frame.displayHeight
        }
        canvas.getContext('2d').drawImage(frame, 0, 0)
        onFrame()
      } finally {
        frame.close()
      }
    },
    error: onError,
  })
  return {
    packet(buffer) {
      const view = new DataView(buffer)
      const flags = view.getBigUint64(0)
      const bytes = new Uint8Array(buffer, 12)
      if (flags & (1n << 63n)) {
        decoder.configure({ codec: codecName(bytes), optimizeForLatency: true })
        config = bytes
        return
      }
      let data = bytes
      if (config) {
        data = new Uint8Array(config.length + bytes.length)
        data.set(config)
        data.set(bytes, config.length)
        config = null
      }
      decoder.decode(
        new EncodedVideoChunk({
          type: flags & (1n << 62n) ? 'key' : 'delta',
          timestamp: Number(flags & ((1n << 62n) - 1n)),
          data,
        }),
      )
    },
    close() {
      if (decoder.state !== 'closed') decoder.close()
    },
  }
}
