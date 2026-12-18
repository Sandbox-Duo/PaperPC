import React, { useEffect, useRef, useState } from 'react';
import { ApplicationSearchResult, NotchtivaConfig } from '../types';
import { bridge } from '../lib/bridge';
import { FolderIcon, LauncherIcon } from './Icons';

interface Props {
  config: NotchtivaConfig;
  onQueryChange: (query: string) => void;
}

function safeColor(value: string, fallback: string): string {
  return /^#[0-9a-f]{6}$/i.test(value) ? value : fallback;
}

export const ApplicationSearch: React.FC<Props> = ({ config, onQueryChange }) => {
  const [query, setQuery] = useState('');
  const [results, setResults] = useState<ApplicationSearchResult[]>([]);
  const [warnings, setWarnings] = useState<string[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionStatus, setActionStatus] = useState<string | null>(null);
  const [refreshVersion, setRefreshVersion] = useState(0);
  const forceRefresh = useRef(false);
  const requestId = useRef(0);
  const sources = {
    desktop: config.appSearchDesktop,
    programFiles: config.appSearchProgramFiles,
    cRoot: config.appSearchCRoot,
  };

  useEffect(() => onQueryChange(query), [query, onQueryChange]);

  useEffect(() => {
    const trimmed = query.trim();
    const currentRequest = ++requestId.current;
    if (!trimmed) {
      setResults([]);
      setWarnings([]);
      setError(null);
      setLoading(false);
      return;
    }

    setLoading(true);
    setError(null);
    const refresh = forceRefresh.current;
    forceRefresh.current = false;
    const timer = window.setTimeout(() => {
      bridge
        .searchApplications(trimmed, sources, refresh)
        .then((response) => {
          if (currentRequest !== requestId.current) return;
          setResults(response.results);
          setWarnings(response.warnings);
        })
        .catch((reason: unknown) => {
          if (currentRequest !== requestId.current) return;
          setResults([]);
          setWarnings([]);
          setError(reason instanceof Error ? reason.message : String(reason));
        })
        .finally(() => {
          if (currentRequest === requestId.current) setLoading(false);
        });
    }, 280);

    return () => window.clearTimeout(timer);
  }, [
    query,
    refreshVersion,
    config.appSearchDesktop,
    config.appSearchProgramFiles,
    config.appSearchCRoot,
  ]);

  const runAction = async (
    action: (path: string) => Promise<void>,
    path: string,
    successMessage: string,
  ) => {
    setActionError(null);
    setActionStatus(null);
    try {
      await action(path);
      setActionStatus(successMessage);
    } catch (reason) {
      setActionError(reason instanceof Error ? reason.message : String(reason));
    }
  };

  const colors = {
    background: safeColor(config.appSearchBackground, '#17191f'),
    text: safeColor(config.appSearchText, '#f5f6fa'),
    accent: safeColor(config.appSearchAccent, '#79a8ff'),
  };
  const style = {
    '--app-search-background': colors.background,
    '--app-search-text': colors.text,
    '--app-search-accent': colors.accent,
  } as React.CSSProperties;
  const isExpanded = Boolean(query.trim());

  return (
    <div className={`app-search ${isExpanded ? 'expanded' : ''}`} style={style}>
      <div className="app-search-input-wrap">
        <LauncherIcon size={15} />
        <input
          aria-label="Pesquisar aplicações"
          className="app-search-input"
          placeholder="Pesquisar aplicações..."
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          onKeyDown={(event) => event.stopPropagation()}
        />
        {loading && <span className="app-search-status">A pesquisar…</span>}
        {query && (
          <button
            type="button"
            className="app-search-clear"
            aria-label="Limpar pesquisa"
            onClick={() => setQuery('')}
          >
            ×
          </button>
        )}
      </div>
      {isExpanded && (
        <div className="app-search-results" role="list" aria-label="Resultados da pesquisa">
          <div className="app-search-results-header">
            <span>Aplicações</span>
            <button
              type="button"
              className="app-search-refresh"
              onClick={() => {
                forceRefresh.current = true;
                setRefreshVersion((value) => value + 1);
              }}
            >
              Actualizar
            </button>
          </div>
          {error &&           <div className="app-search-message error">{error}</div>}
          {!error && !loading && results.length === 0 && (
            <div className="app-search-message">Não foram encontradas aplicações.</div>
          )}
          {results.map((result) => (
            <div className="app-search-result" key={result.path} role="listitem">
              <div className="app-search-result-icon">
                {result.icon_data_url ? (
                  <img src={result.icon_data_url} alt="" width={32} height={32} />
                ) : (
                  <LauncherIcon size={20} />
                )}
              </div>
              <div className="app-search-result-info">
                <strong title={result.name}>{result.name}</strong>
                <span title={result.path}>{result.path}</span>
                <small>{result.source}</small>
              </div>
              <div className="app-search-actions">
                <button
                  type="button"
                  title="Abrir aplicação"
                  aria-label={`Abrir ${result.name}`}
                  onClick={() =>
                    void runAction(bridge.openSearchedApplication, result.path, `A abrir ${result.name}.`)
                  }
                >
                  Abrir
                </button>
                <button
                  type="button"
                  title="Copiar caminho"
                  aria-label={`Copiar caminho de ${result.name}`}
                  onClick={() =>
                    void runAction(bridge.copySearchedApplicationPath, result.path, 'Caminho copiado.')
                  }
                >
                  Copiar
                </button>
                <button
                  type="button"
                  title="Abrir localização"
                  aria-label={`Abrir localização de ${result.name}`}
                  onClick={() =>
                    void runAction(bridge.revealSearchedApplication, result.path, 'Localização aberta.')
                  }
                >
                  <FolderIcon size={13} />
                </button>
              </div>
            </div>
          ))}
          {(actionError || actionStatus || warnings.length > 0) && (
            <div className={`app-search-message ${actionError ? 'error' : ''}`}>
              {actionError || actionStatus || warnings[0]}
            </div>
          )}
        </div>
      )}
    </div>
  );
};
