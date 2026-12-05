import React from 'react'
import { interpolate, useCurrentFrame, useVideoConfig } from 'remotion'
import { clamp, rise } from '../lib/ease'
import { color, font } from '../theme'
import { Mark } from './Mark'

/**
 * A generic modern phone (no brand), 390x844 CSS screen inside a slim bezel.
 * The ring and the approval happen in a Matrix chat app on the phone, so the
 * screens below are deliberately neutral system-style UI with "Jatayu" as the
 * caller/sender -- never presented as a Jatayu phone app.
 */
export const PhoneFrame: React.FC<{ scale?: number; children: React.ReactNode; style?: React.CSSProperties }> = ({ scale = 1, children, style }) => (
  <div
    style={{
      width: 414 * scale,
      height: 868 * scale,
      borderRadius: 66 * scale,
      padding: 12 * scale,
      background: 'linear-gradient(160deg, #3a3d4f 0%, #15161d 40%, #0c0d12 100%)',
      boxShadow: `0 ${60 * scale}px ${120 * scale}px rgba(0,0,0,0.6), 0 0 0 ${1.5 * scale}px rgba(255,255,255,0.12), inset 0 0 0 ${2 * scale}px rgba(255,255,255,0.06)`,
      ...style,
    }}
  >
    <div style={{ position: 'relative', width: 390 * scale, height: 844 * scale, borderRadius: 54 * scale, overflow: 'hidden', background: '#000' }}>
      <div style={{ position: 'absolute', inset: 0, transform: `scale(${scale})`, transformOrigin: '0 0', width: 390, height: 844 }}>
        {children}
        {/* camera pill */}
        <div style={{ position: 'absolute', top: 11, left: 390 / 2 - 60, width: 120, height: 34, borderRadius: 20, background: '#000', zIndex: 10 }} />
      </div>
    </div>
  </div>
)

const statusBar = (time = '15:00') => (
  <div style={{ position: 'absolute', top: 16, left: 34, right: 30, display: 'flex', justifyContent: 'space-between', color: '#fff', fontFamily: font.sans, fontSize: 16, fontWeight: 600, zIndex: 5 }}>
    <span>{time}</span>
    <span style={{ display: 'flex', gap: 6, alignItems: 'center' }}>
      <svg width="18" height="12" viewBox="0 0 18 12"><g fill="#fff">{[0, 1, 2, 3].map((i) => <rect key={i} x={i * 4.5} y={9 - i * 3} width="3" height={3 + i * 3} rx="1" />)}</g></svg>
      <svg width="26" height="12" viewBox="0 0 26 12"><rect x="0.5" y="0.5" width="22" height="11" rx="3" fill="none" stroke="#fff" opacity="0.5" /><rect x="2" y="2" width="16" height="8" rx="2" fill="#fff" /><rect x="23.5" y="4" width="2" height="4" rx="1" fill="#fff" opacity="0.5" /></svg>
    </span>
  </div>
)

const Avatar: React.FC<{ size: number; ring?: number }> = ({ size, ring = 0 }) => (
  <div style={{ position: 'relative', width: size, height: size }}>
    {ring > 0 &&
      [0, 1, 2].map((i) => {
        const t = (ring + i / 3) % 1
        return (
          <div
            key={i}
            style={{ position: 'absolute', inset: 0, borderRadius: '50%', border: '2px solid rgba(255,180,90,0.5)', transform: `scale(${1 + t * 0.9})`, opacity: 1 - t }}
          />
        )
      })}
    <div
      style={{
        position: 'absolute',
        inset: 0,
        borderRadius: '50%',
        background: `radial-gradient(circle at 50% 35%, ${color.midnightHi}, ${color.midnightLo})`,
        display: 'grid',
        placeItems: 'center',
        boxShadow: '0 10px 30px rgba(0,0,0,0.4), inset 0 0 0 1px rgba(255,255,255,0.12)',
      }}
    >
      <Mark size={size * 0.62} glow={0.4} />
    </div>
  </div>
)

const RoundBtn: React.FC<{ bg: string; icon: React.ReactNode; label?: string; press?: number }> = ({ bg, icon, label, press = 0 }) => (
  <div style={{ display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 10 }}>
    <div style={{ width: 76, height: 76, borderRadius: '50%', background: bg, display: 'grid', placeItems: 'center', transform: `scale(${1 - press * 0.1})`, boxShadow: '0 8px 24px rgba(0,0,0,0.35)' }}>{icon}</div>
    {label && <span style={{ color: 'rgba(255,255,255,0.85)', fontFamily: font.sans, fontSize: 15 }}>{label}</span>}
  </div>
)

const phoneIcon = (rot = 0) => (
  <svg width="34" height="34" viewBox="0 0 24 24" style={{ transform: `rotate(${rot}deg)` }}>
    <path fill="#fff" d="M6.6 10.8a15.1 15.1 0 0 0 6.6 6.6l2.2-2.2a1 1 0 0 1 1-.25 11.4 11.4 0 0 0 3.6.57 1 1 0 0 1 1 1V20a1 1 0 0 1-1 1A17 17 0 0 1 3 4a1 1 0 0 1 1-1h3.5a1 1 0 0 1 1 1c0 1.25.2 2.45.57 3.57a1 1 0 0 1-.25 1z" />
  </svg>
)

const wallpaper = (
  <div style={{ position: 'absolute', inset: 0, background: `radial-gradient(120% 70% at 50% 10%, #3b3f86 0%, #1b1e4f 45%, #0a0b22 100%)` }}>
    <div style={{ position: 'absolute', inset: 0, background: 'radial-gradient(60% 40% at 50% 85%, rgba(255,140,60,0.18), transparent 70%)' }} />
  </div>
)

/** Incoming call: caller "Jatayu", ringing pulse; `accept` = frame (relative) the green button is pressed. */
export const IncomingCall: React.FC<{ accept?: number; time?: string }> = ({ accept = Infinity, time }) => {
  const f = useCurrentFrame()
  const { fps } = useVideoConfig()
  const ring = (f / fps / 1.6) % 1
  const press = f >= accept - 3 && f <= accept + 5 ? 1 - Math.abs(f - accept) / 5 : 0
  return (
    <div style={{ position: 'absolute', inset: 0 }}>
      {wallpaper}
      {statusBar(time)}
      <div style={{ position: 'absolute', top: 130, width: '100%', display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 22, fontFamily: font.sans }}>
        <Avatar size={120} ring={ring} />
        <div style={{ color: '#fff', fontSize: 40, fontWeight: 600, letterSpacing: '-0.02em' }}>Jatayu</div>
        <div style={{ color: 'rgba(255,255,255,0.65)', fontSize: 18 }}>Incoming voice call</div>
      </div>
      <div style={{ position: 'absolute', bottom: 90, width: '100%', display: 'flex', justifyContent: 'space-around', padding: '0 40px' }}>
        <RoundBtn bg="#ff3b30" icon={phoneIcon(135)} label="Decline" />
        <RoundBtn bg="#34c759" icon={phoneIcon(0)} label="Accept" press={press} />
      </div>
    </div>
  )
}

/** On the call: timer and a live waveform. `level(f)` 0..1 drives the bars (who is talking). */
export const OnCall: React.FC<{ startSeconds?: number; level?: (f: number) => number; time?: string }> = ({ startSeconds = 0, level, time }) => {
  const f = useCurrentFrame()
  const { fps } = useVideoConfig()
  const secs = Math.floor(startSeconds + f / fps)
  const lv = level ? level(f) : 0.5
  return (
    <div style={{ position: 'absolute', inset: 0 }}>
      {wallpaper}
      {statusBar(time)}
      <div style={{ position: 'absolute', top: 120, width: '100%', display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 16, fontFamily: font.sans }}>
        <Avatar size={96} />
        <div style={{ color: '#fff', fontSize: 34, fontWeight: 600, letterSpacing: '-0.02em' }}>Jatayu</div>
        <div style={{ color: 'rgba(255,255,255,0.65)', fontSize: 18, fontVariantNumeric: 'tabular-nums' }}>
          {Math.floor(secs / 60)}:{String(secs % 60).padStart(2, '0')}
        </div>
      </div>
      <div style={{ position: 'absolute', top: 420, left: 60, right: 60, height: 90, display: 'flex', alignItems: 'center', justifyContent: 'center', gap: 6 }}>
        {Array.from({ length: 23 }).map((_, i) => {
          const wob = Math.abs(Math.sin(f * 0.37 + i * 0.9) * Math.cos(f * 0.21 + i * 1.7))
          const center = 1 - Math.abs(i - 11) / 12
          const h = 6 + lv * 80 * (0.25 + 0.75 * wob) * (0.35 + 0.65 * center)
          return <div key={i} style={{ width: 6, height: h, borderRadius: 3, background: `linear-gradient(${color.goldHi}, ${color.goldLo})`, opacity: 0.55 + lv * 0.45 }} />
        })}
      </div>
      <div style={{ position: 'absolute', bottom: 90, width: '100%', display: 'flex', justifyContent: 'space-around', padding: '0 34px' }}>
        <RoundBtn bg="rgba(255,255,255,0.16)" icon={<svg width="30" height="30" viewBox="0 0 24 24"><path fill="#fff" d="M12 14a3 3 0 0 0 3-3V5a3 3 0 0 0-6 0v6a3 3 0 0 0 3 3zm5-3a5 5 0 0 1-10 0H5a7 7 0 0 0 6 6.9V21h2v-3.1A7 7 0 0 0 19 11z" /></svg>} label="Mute" />
        <RoundBtn bg="rgba(255,255,255,0.16)" icon={<svg width="30" height="30" viewBox="0 0 24 24"><path fill="#fff" d="M3 10v4h4l5 5V5L7 10H3zm13.5 2A4.5 4.5 0 0 0 14 8v8a4.5 4.5 0 0 0 2.5-4z" /></svg>} label="Speaker" />
        <RoundBtn bg="#ff3b30" icon={phoneIcon(135)} label="End" />
      </div>
    </div>
  )
}

/**
 * The Matrix chat with the bot, showing the real outward question:
 * "**This reaches someone outside your vault.**" + the quoted draft +
 * "Reply **yes** or **no**." with ✅ ❌ reactions under it (relay/say.rs,
 * matrix/speaking.rs). `tap` = frame the ✅ is tapped; `sent` = frame the
 * bot's confirmation appears.
 */
export const ChatApproval: React.FC<{
  to: string
  cc?: string
  subject: string
  quote: string
  tap?: number
  sent?: number
  sentText?: string
  time?: string
}> = ({ to, cc, subject, quote, tap = Infinity, sent = Infinity, sentText = 'Sent.', time }) => {
  const f = useCurrentFrame()
  const inT = interpolate(f, [0, 14], [0, 1], { ...clamp, easing: rise })
  const tapped = f >= tap
  const press = f >= tap - 3 && f <= tap + 5 ? 1 - Math.abs(f - tap) / 5 : 0
  const sentT = interpolate(f, [sent, sent + 12], [0, 1], { ...clamp, easing: rise })
  return (
    <div style={{ position: 'absolute', inset: 0, background: '#0f1020', fontFamily: font.sans }}>
      {statusBar(time)}
      <div style={{ position: 'absolute', top: 54, left: 0, right: 0, height: 64, display: 'flex', alignItems: 'center', gap: 12, padding: '0 18px', borderBottom: '1px solid rgba(255,255,255,0.08)' }}>
        <span style={{ color: 'rgba(255,255,255,0.7)', fontSize: 28, marginRight: 4 }}>‹</span>
        <Avatar size={38} />
        <div>
          <div style={{ color: '#fff', fontSize: 17, fontWeight: 600 }}>Jatayu</div>
          <div style={{ color: 'rgba(255,255,255,0.5)', fontSize: 13 }}>end-to-end encrypted</div>
        </div>
      </div>
      <div style={{ position: 'absolute', top: 140, left: 14, right: 40, opacity: inT, transform: `translateY(${(1 - inT) * 20}px)` }}>
        <div style={{ background: '#22244a', borderRadius: '20px 20px 20px 6px', padding: '14px 16px', color: '#fff', fontSize: 16, lineHeight: 1.4 }}>
          <div style={{ fontWeight: 700 }}>This reaches someone outside your vault.</div>
          <div style={{ marginTop: 10, paddingLeft: 12, borderLeft: `3px solid ${color.gold}`, color: 'rgba(255,255,255,0.85)', fontSize: 15 }}>
            <div style={{ color: 'rgba(255,255,255,0.6)', fontSize: 13 }}>To {to}{cc ? ` · Cc ${cc}` : ''}</div>
            <div style={{ fontWeight: 600, margin: '4px 0' }}>{subject}</div>
            <div>{quote}</div>
          </div>
          <div style={{ marginTop: 10 }}>
            Reply <b>yes</b> or <b>no</b>.
          </div>
        </div>
        <div style={{ display: 'flex', gap: 8, marginTop: 8 }}>
          {[['✅', tapped ? 2 : 1, tapped], ['❌', 1, false]].map(([e, n, on], i) => (
            <div
              key={i}
              style={{
                display: 'flex', alignItems: 'center', gap: 6, padding: '6px 12px', borderRadius: 16,
                background: on ? 'rgba(255,179,71,0.22)' : 'rgba(255,255,255,0.08)',
                border: on ? `1px solid ${color.gold}` : '1px solid rgba(255,255,255,0.12)',
                color: '#fff', fontSize: 16, transform: i === 0 ? `scale(${1 + press * 0.15})` : undefined,
              }}
            >
              <span>{e as string}</span>
              <span style={{ fontSize: 13, opacity: 0.8 }}>{n as number}</span>
            </div>
          ))}
        </div>
      </div>
      {f >= sent && (
        <div style={{ position: 'absolute', top: 470, left: 14, right: 80, opacity: sentT, transform: `translateY(${(1 - sentT) * 16}px)` }}>
          <div style={{ display: 'inline-block', background: '#22244a', borderRadius: '20px 20px 20px 6px', padding: '12px 16px', color: '#fff', fontSize: 16 }}>{sentText}</div>
        </div>
      )}
      <div style={{ position: 'absolute', bottom: 30, left: 14, right: 14, height: 48, borderRadius: 24, background: 'rgba(255,255,255,0.07)', border: '1px solid rgba(255,255,255,0.1)', color: 'rgba(255,255,255,0.4)', display: 'flex', alignItems: 'center', padding: '0 18px', fontSize: 16 }}>Message</div>
    </div>
  )
}
