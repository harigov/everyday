import React, { createContext, useContext } from 'react'

/** Which cut is rendering: the 16:9 film, or the 9:16 social cut. */
export type Layout = { tall: boolean; W: number; H: number; cut: 'film' | 'social' }
const Ctx = createContext<Layout>({ tall: false, W: 1920, H: 1080, cut: 'film' })
export const LayoutProvider: React.FC<{ value: Layout; children: React.ReactNode }> = ({ value, children }) => <Ctx.Provider value={value}>{children}</Ctx.Provider>
export const useLayout = () => useContext(Ctx)
