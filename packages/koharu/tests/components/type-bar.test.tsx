import { QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { TypeBar } from '@/components/editor/TypeBar'
import { fontsKey, pageKey, preferencesKey, queryClient } from '@/lib/queries'
import { setStyle } from '@/lib/scene'
import { useKoharuStore } from '@/lib/store'
import { commands, type Change, type Layer, type Op } from '@koharu/ipc/protocol'

const bounds = { x: 0, y: 0, width: 80, height: 40 }
const content = [{ insert: 'Hello' }]
const base = { visible: true, locked: false, opacity: 1, blend: 'normal', attributes: {} } as const

afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
  queryClient.clear()
  useKoharuStore.setState({ selectedLayers: [], selectionBounds: null, typing: null })
})

/** Selects a balloon's translation in a path and one outside balloons in a box, both fitted by
 * `fit`, then a growing box, point text, and a block not translated yet, and picks `choice` in
 * the type bar's font size menu. Returns the frame edits it sent. */
async function chooseSize(fit: 'none' | 'best', choice: string): Promise<() => Op[][]> {
  const layers: Layer[] = [
    {
      ...base,
      id: 'balloon',
      name: 'balloon',
      kind: 'block',
      source: { content },
      translation: { content, frame: { path: { path: 'M0 0H80V40H0Z', fit } } },
    },
    {
      ...base,
      id: 'sign',
      name: 'sign',
      kind: 'block',
      source: { content },
      translation: { content, frame: { box: { bounds, fit } } },
    },
    {
      ...base,
      id: 'note',
      name: 'note',
      kind: 'text',
      content,
      frame: { box: { bounds, fit: 'grow' } },
    },
    { ...base, id: 'caption', name: 'caption', kind: 'text', content, frame: 'point' },
    {
      ...base,
      id: 'untranslated',
      name: 'untranslated',
      kind: 'block',
      source: { content, frame: { box: { bounds } } },
    },
  ]
  queryClient.setQueryData(pageKey, { id: 'p', size: bounds, background: null, layers })
  queryClient.setQueryData(preferencesKey, { renderer: {} })
  queryClient.setQueryData(fontsKey, [])
  useKoharuStore.setState({ selectedLayers: layers.map(({ id }) => id), selectionBounds: bounds })
  const edit = vi.spyOn(commands, 'edit').mockResolvedValue({
    revision: '2',
    created: [],
    layers: [],
    pages: { added: [], removed: [], changed: [], reordered: false },
    history: { current: 1, steps: [] },
  } satisfies Change)
  render(
    <QueryClientProvider client={queryClient}>
      <TypeBar />
    </QueryClientProvider>,
  )
  fireEvent.click(screen.getByLabelText('Choose font size'))
  fireEvent.click(await screen.findByRole('menuitemradio', { name: choice }))
  return () =>
    edit.mock.calls.filter(([{ label }]) => label === 'update_layer').map(([{ ops }]) => ops)
}

const translated = (layer: string, frame: 'box' | 'path', fit: string): Op => ({
  op: 'update_layer',
  layer,
  patch: { translation: { frame: { [frame]: { fit } } } },
})

describe('type bar font size', () => {
  it('stops each fitted frame, a box or a path, fitting a chosen size, in one step', async () => {
    const frameEdits = await chooseSize('best', '24')
    await waitFor(() =>
      expect(frameEdits()).toEqual([
        [
          translated('balloon', 'path', 'none'),
          translated('sign', 'box', 'none'),
          translated('untranslated', 'box', 'none'),
        ],
      ]),
    )
  })

  it('fits each frame, a box or a path, for Auto, leaving texts without one alone', async () => {
    const frameEdits = await chooseSize('none', 'Auto')
    await waitFor(() =>
      expect(frameEdits()).toEqual([
        [
          translated('balloon', 'path', 'best'),
          translated('sign', 'box', 'best'),
          { op: 'update_layer', layer: 'note', patch: { frame: { box: { fit: 'best' } } } },
          translated('untranslated', 'box', 'best'),
        ],
      ]),
    )
  })
})

describe('restyling a text', () => {
  it('takes its characters own size off and keeps their ruby', async () => {
    const edit = vi.spyOn(commands, 'edit').mockResolvedValue({
      revision: '2',
      created: [],
      layers: [],
      pages: { added: [], removed: [], changed: [], reordered: false },
      history: { current: 1, steps: [] },
    } satisfies Change)
    const spans = [{ insert: 'sword', ruby: 'Excalibur', attributes: { size: 40, weight: 700 } }]
    const layer: Layer = { ...base, id: 't', name: 't', kind: 'text', content: spans }
    await setStyle([layer], { chars: { size: 24 } })
    expect(edit.mock.lastCall?.[0].ops[1]).toEqual({
      op: 'set_rich_text',
      layer: 't',
      spans: [{ insert: 'sword', ruby: 'Excalibur', attributes: { weight: 700 } }],
    })
  })
})

describe('type bar line height', () => {
  function setupTypeBar(
    layers: Layer[],
    typing: ReturnType<typeof useKoharuStore.getState>['typing'] = null,
  ) {
    queryClient.setQueryData(pageKey, { id: 'p', size: bounds, background: null, layers })
    queryClient.setQueryData(preferencesKey, { renderer: {} })
    queryClient.setQueryData(fontsKey, [])
    useKoharuStore.setState({
      tool: 'select',
      selectedLayers: layers.map(({ id }) => id),
      selectionBounds: bounds,
      typing,
    })
    const edit = vi.spyOn(commands, 'edit').mockResolvedValue({
      revision: '2',
      created: [],
      layers: [],
      pages: { added: [], removed: [], changed: [], reordered: false },
      history: { current: 1, steps: [] },
    } satisfies Change)
    render(
      <QueryClientProvider client={queryClient}>
        <TypeBar />
      </QueryClientProvider>,
    )
    return edit
  }

  function enterAndCommit(input: HTMLInputElement, raw: string) {
    fireEvent.focus(input)
    fireEvent.change(input, { target: { value: raw } })
    fireEvent.keyDown(input, { key: 'Enter' })
    fireEvent.blur(input)
  }

  it('shows mixed empty value across differing layers, updates presets on blocks and texts, and resets with Auto', async () => {
    const layers: Layer[] = [
      {
        ...base,
        id: 'balloon',
        name: 'balloon',
        kind: 'block',
        source: { content },
        translation: { content, frame: { path: { path: 'M0 0H80V40H0Z', fit: 'best' } } },
      },
      {
        ...base,
        id: 'caption',
        name: 'caption',
        kind: 'text',
        content,
        style: { line_height: 1.4 },
        frame: 'point',
      },
    ]
    const edit = setupTypeBar(layers)

    expect((screen.getByTestId('type-leading') as HTMLInputElement).value).toBe('')
    fireEvent.click(screen.getByLabelText('Choose line height'))
    fireEvent.click(await screen.findByRole('menuitemradio', { name: '1.5' }))
    await waitFor(() =>
      expect(edit.mock.lastCall?.[0].ops).toEqual([
        {
          op: 'update_layer',
          layer: 'balloon',
          patch: { translation: { style: { line_height: 1.5 } } },
        },
        { op: 'update_layer', layer: 'caption', patch: { style: { line_height: 1.5 } } },
      ]),
    )

    fireEvent.click(await screen.findByRole('menuitemradio', { name: 'Auto' }))
    await waitFor(() =>
      expect(edit.mock.lastCall?.[0].ops).toEqual([
        {
          op: 'update_layer',
          layer: 'balloon',
          patch: { translation: { style: { line_height: null } } },
        },
        { op: 'update_layer', layer: 'caption', patch: { style: { line_height: null } } },
      ]),
    )
  })

  it('accepts decimals up to 6 places and boundary values 0.1 and 256 without rounding', async () => {
    const layers: Layer[] = [
      {
        ...base,
        id: 'balloon',
        name: 'balloon',
        kind: 'block',
        source: { content },
        translation: { content, style: { line_height: 1.2 }, frame: 'point' },
      },
      {
        ...base,
        id: 'note',
        name: 'note',
        kind: 'text',
        content,
        style: { line_height: 1.2 },
        frame: 'point',
      },
    ]
    const edit = setupTypeBar(layers)
    const input = screen.getByTestId('type-leading') as HTMLInputElement
    expect(input.value).toBe('1.2')

    for (const expected of [0.1, 0.83, 1.237, 1.123456, 2.75, 3, 256]) {
      enterAndCommit(input, expected === 3 ? '3.0' : String(expected))
      await waitFor(() =>
        expect(edit.mock.lastCall?.[0].ops).toEqual([
          {
            op: 'update_layer',
            layer: 'balloon',
            patch: { translation: { style: { line_height: expected } } },
          },
          { op: 'update_layer', layer: 'note', patch: { style: { line_height: expected } } },
        ]),
      )
      expect(input.value).toBe(String(expected))
    }
  })

  it('rejects invalid, empty, out-of-range (<0.1 or >256), and Escape-cancelled edits while preserving the previous value', async () => {
    const layers: Layer[] = [
      {
        ...base,
        id: 'caption',
        name: 'caption',
        kind: 'text',
        content,
        style: { line_height: 1.237 },
        frame: 'point',
      },
    ]
    const edit = setupTypeBar(layers)
    const input = screen.getByTestId('type-leading') as HTMLInputElement
    expect(input.value).toBe('1.237')

    for (const invalid of ['0', '-1', '0.05', '0.099', '256.001', '257', '1000', '.', '']) {
      enterAndCommit(input, invalid)
      await waitFor(() => expect(input.value).toBe('1.237'))
    }

    fireEvent.focus(input)
    fireEvent.change(input, { target: { value: '1.9' } })
    fireEvent.keyDown(input, { key: 'Escape' })
    fireEvent.blur(input)
    await waitFor(() => expect(input.value).toBe('1.237'))

    expect(edit).not.toHaveBeenCalled()
  })

  it('disables line height when typing without committed target layers', () => {
    setupTypeBar([], { layer: null, chars: {}, mixed: [], base: null, annotating: false })
    expect(screen.getByTestId('type-leading')).toBeDisabled()
    expect(screen.getByLabelText('Choose line height')).toBeDisabled()
  })

  it('keeps font-size and border-width entry and bounds behavior intact', async () => {
    const layers: Layer[] = [
      {
        ...base,
        id: 'caption',
        name: 'caption',
        kind: 'text',
        content,
        style: { chars: { size: 24, stroke_width: 3, stroke: [1, 1, 1, 1] } },
        frame: 'point',
      },
    ]
    const edit = setupTypeBar(layers)

    const sizeInput = screen.getByTestId('type-size') as HTMLInputElement
    expect(sizeInput.value).toBe('24')
    enterAndCommit(sizeInput, '0.1')
    await waitFor(() => expect(sizeInput.value).toBe('24'))
    enterAndCommit(sizeInput, '2000')
    await waitFor(() => expect(sizeInput.value).toBe('24'))
    expect(edit).not.toHaveBeenCalled()

    enterAndCommit(sizeInput, '18.5')
    await waitFor(() =>
      expect(edit.mock.lastCall?.[0].ops).toEqual([
        {
          op: 'update_layer',
          layer: 'caption',
          patch: { style: { chars: { size: 18.5 } } },
        },
      ]),
    )

    const borderInput = screen.getByLabelText('Border width') as HTMLInputElement
    expect(borderInput.value).toBe('3')
    enterAndCommit(borderInput, '40')
    await waitFor(() => expect(borderInput.value).toBe('3'))
    enterAndCommit(borderInput, '4.5')
    await waitFor(() =>
      expect(edit.mock.lastCall?.[0].ops).toEqual([
        {
          op: 'update_layer',
          layer: 'caption',
          patch: { style: { chars: { stroke_width: 4.5, stroke: [1, 1, 1, 1] } } },
        },
      ]),
    )
  })
})
