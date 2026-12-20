import { fireEvent, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'
import { ContractLogsProvider } from '../context/ContractLogsContext'
import { loadSavedLogSearches, saveSavedLogSearches } from '../lib/savedLogSearches'
import { ContractLogsPage } from '../pages/ContractLogsPage'

describe('saved contract log searches', () => {
  beforeEach(() => {
    globalThis.localStorage.clear()
  })

  it('persists query text and all filters, including date ranges', () => {
    const searches = [{
      id: 'search-1',
      name: 'Failed withdrawals',
      query: 'insufficient funds',
      filters: {
        operation: 'withdraw' as const,
        status: 'error' as const,
        dateFrom: new Date('2026-01-10T00:00:00.000Z'),
        dateTo: new Date('2026-01-20T00:00:00.000Z'),
      },
    }]

    saveSavedLogSearches(searches)
    const [savedSearch] = loadSavedLogSearches()

    expect(savedSearch).toEqual(searches[0])
  })

  it('rejects malformed saved search data instead of silently discarding it', () => {
    globalThis.localStorage.setItem('safe-haven-saved-contract-log-searches', '[{"name":"broken"}]')

    expect(() => loadSavedLogSearches()).toThrow('A saved search has an invalid format.')
  })

  it('restores saved text, status, and date criteria in the log search controls', () => {
    render(
      <ContractLogsProvider>
        <ContractLogsPage />
      </ContractLogsProvider>,
    )

    fireEvent.change(screen.getByLabelText('Search contract logs'), {
      target: { value: 'failed withdrawal' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Filters' }))
    fireEvent.change(screen.getByLabelText('Status'), { target: { value: 'error' } })
    fireEvent.change(screen.getByLabelText('From Date'), { target: { value: '2026-03-01' } })
    fireEvent.click(screen.getByRole('button', { name: 'Apply Filters' }))

    fireEvent.change(screen.getByLabelText('Saved search name'), {
      target: { value: 'Failed withdrawals' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Save current search' }))
    fireEvent.change(screen.getByLabelText('Search contract logs'), {
      target: { value: 'different query' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Load' }))

    expect(screen.getByLabelText('Search contract logs')).toHaveProperty('value', 'failed withdrawal')
    fireEvent.click(screen.getByRole('button', { name: 'Filters' }))
    expect(screen.getByLabelText('Status')).toHaveProperty('value', 'error')
    expect(screen.getByLabelText('From Date')).toHaveProperty('value', '2026-03-01')
  })
})
