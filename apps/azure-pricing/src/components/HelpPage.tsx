import { AppInfo } from '../types';
import { errText, intakeStarter } from '../lib/api';
import { downloadText } from '../lib/format';
import { useState } from 'react';
import { PrerequisitesCard } from './PrerequisitesCard';

interface HelpPageProps {
  info: AppInfo | null;
  onClearCache: () => void;
}

export function HelpPage({ info, onClearCache }: HelpPageProps) {
  const [templateError, setTemplateError] = useState('');
  const downloadTemplate = async () => {
    setTemplateError('');
    try {
      const md = await intakeStarter({ projectName: '', scenario: 'new-landing-zone', environments: [], primaryRegion: '', secondaryRegion: '', categories: [] });
      downloadText('azure-intake-template.md', md, 'text/markdown;charset=utf-8');
    } catch (e) {
      setTemplateError(`Could not create the template: ${errText(e)}`);
    }
  };
  const cacheAge = info?.cache.newestEpoch ? new Date(info.cache.newestEpoch * 1000).toLocaleString() : 'never';
  return (
    <>
      <div className="mb-3">
        <PrerequisitesCard />
      </div>
      <div className="row">
        <div className="col-8">
          <div className="card">
            <div className="card-header">
              <h2 className="card-title">Using the calculator</h2>
            </div>
            <div className="card-body help-body">
              <h3>1. Import a design</h3>
              <p>
                No design yet? Download the{' '}
                <a
                  href="#"
                  onClick={(e) => {
                    e.preventDefault();
                    downloadTemplate();
                  }}
                >
                  standard intake template (.md)
                </a>
                . Give it to any AI assistant: it interviews you and writes a design that <strong>Import Design</strong>{' '}
                reads with no AI key. Missing values come back as questions, and the estimate can export a follow-up file
                with only the open ones.
              </p>
              {templateError && <div className="alert alert-danger">{templateError}</div>}
              <p>
                Paste a design or open a Markdown, text or Bicep file on <strong>Import Design</strong>. The AI model you
                picked in <strong>AI Setup</strong> lists every billable item (a cloud provider asks you first). It never prices anything, and it never fills in a size the design
                does not state: those become open questions.
              </p>
              <h3>2. Review the estimate</h3>
              <p>
                Each resource expands into every meter it really bills. A Windows VM brings compute with the license,
                and under a reservation the license is priced separately. A VM can also bring its OS disk. Expand a row
                to see every line, its exact meter and the date the price took effect.
              </p>
              <h3>3. Answer the questions</h3>
              <p>Red rows and open questions need a value from you. Dashed outlines on the diagram mark assumptions.</p>
              <h3>4. Save and share</h3>
              <p>
                Save to the library, then export CSV (for Excel), Markdown, JSON (to move an estimate to another PC) or
                print to PDF. The network diagram exports as Visio, PNG or SVG.
              </p>
            </div>
          </div>
          <div className="card mt-3">
            <div className="card-header">
              <h2 className="card-title">Why these numbers are accurate</h2>
            </div>
            <div className="card-body help-body">
              <ul>
                <li>
                  Prices come from the official Azure Retail Prices API (version 2023-01-01-preview), list prices in
                  USD.
                </li>
                <li>All money math is exact decimal arithmetic in Rust, never floating point.</li>
                <li>
                  Non-primary meter rows are used: East US 2 data transfer, VPN Gateway, Bastion and Firewall only exist
                  as non-primary rows, so filtering them out would price them at zero.
                </li>
                <li>
                  Reservation prices are whole-term prices; they are divided by 12 or 36 months, not treated as hourly.
                </li>
                <li>
                  Load balancer, NAT gateway, private endpoints and VNet peering are priced in the API's Global region;
                  Front Door and DNS in billing zone 1.
                </li>
                <li>Tiered meters (data transfer, storage, requests, DNS zones) are priced tier by tier.</li>
                <li>A line that cannot be priced shows an error and is never counted as zero.</li>
                <li>Each pricing rule is tested against real API rows with hand-worked expected totals.</li>
              </ul>
              <p className="text-muted mb-0">
                Not included: negotiated EA or MCA discounts, taxes, Azure credits, and meters a rule does not cover.
                Use a custom meter line for anything else.
              </p>
            </div>
          </div>
        </div>
        <div className="col-4">
          <div className="card">
            <div className="card-header">
              <h2 className="card-title">About</h2>
            </div>
            <div className="card-body small d-flex flex-column gap-2">
              <div>Version {info?.version || ''}</div>
              <div className="text-muted">
                An independent open source tool. It has no connection with Microsoft. Azure is a trademark of the Microsoft
                group of companies.
              </div>
              <div>
                Price cache: {info?.cache.entries ?? 0} queries, {info?.cache.rows ?? 0} rows. Newest fetch: {cacheAge}.
                Prices older than 7 days are fetched again.
              </div>
              <div className="text-muted" style={{ wordBreak: 'break-all' }}>
                Data folder: {info?.dataDir}
              </div>
              <button className="btn btn-sm" type="button" onClick={onClearCache}>
                Clear price cache
              </button>
            </div>
          </div>
        </div>
      </div>
    </>
  );
}
