import { useState } from 'react';
import { errText, searchPrices } from '../lib/api';
import { unitMoney } from '../lib/format';
import { REGIONS, SERVICE_SUGGESTIONS } from '../data/regions';
import { PriceQuery, PriceRow } from '../types';

const EMPTY: PriceQuery = {
  serviceName: 'Virtual Machines',
  region: 'eastus2',
  armSkuName: 'Standard_D2s_v5',
  productName: '',
  skuName: '',
  meterName: '',
  contains: '',
  priceType: 'Consumption'
};

export function PriceExplorerPage() {
  const [q, setQ] = useState<PriceQuery>(EMPTY);
  const [rows, setRows] = useState<PriceRow[]>([]);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState('');
  const [hideSpot, setHideSpot] = useState(true);

  const set = (k: keyof PriceQuery, v: string) => setQ((prev) => ({ ...prev, [k]: v }));
  const run = async () => {
    setBusy(true);
    setMsg('');
    try {
      const r = await searchPrices(q);
      setRows(r);
      setMsg(`${r.length} row(s). Names are case-sensitive; non-primary rows are real prices, not duplicates.`);
    } catch (err) {
      setMsg(errText(err));
    } finally {
      setBusy(false);
    }
  };
  const shown = rows.filter((r) => !hideSpot || !/ (Spot|Low Priority)$/.test(r.skuName)).slice(0, 500);

  return (
    <div className="d-flex flex-column gap-3">
      <div className="card">
        <div className="card-header">
          <h2 className="card-title">Query the Azure Retail Prices API</h2>
          <span className="text-muted small">
            Use it to find exact meter names for custom lines and to check a price.
          </span>
        </div>
        <div className="card-body">
          <div className="row">
            <div className="col-4">
              <label className="form-label">serviceName</label>
              <input
                className="form-control"
                list="svcList"
                value={q.serviceName}
                onChange={(e) => set('serviceName', e.target.value)}
              />
              <datalist id="svcList">
                {SERVICE_SUGGESTIONS.map((s) => (
                  <option key={s} value={s} />
                ))}
              </datalist>
            </div>
            <div className="col-4">
              <label className="form-label">armRegionName</label>
              <input
                className="form-control"
                list="regList"
                value={q.region}
                onChange={(e) => set('region', e.target.value)}
              />
              <datalist id="regList">
                <option value="Global" />
                <option value="Zone 1" />
                {REGIONS.map((r) => (
                  <option key={r.id} value={r.id} />
                ))}
              </datalist>
              <div className="form-hint">Load balancer, NAT gateway, private link and peering use Global</div>
            </div>
            <div className="col-4">
              <label className="form-label">type</label>
              <select className="form-select" value={q.priceType} onChange={(e) => set('priceType', e.target.value)}>
                <option value="">Any</option>
                <option value="Consumption">Consumption</option>
                <option value="Reservation">Reservation</option>
                <option value="DevTestConsumption">DevTestConsumption</option>
              </select>
            </div>
            <div className="col-4">
              <label className="form-label">armSkuName</label>
              <input
                className="form-control"
                value={q.armSkuName}
                onChange={(e) => set('armSkuName', e.target.value)}
              />
            </div>
            <div className="col-4">
              <label className="form-label">productName</label>
              <input
                className="form-control"
                value={q.productName}
                onChange={(e) => set('productName', e.target.value)}
              />
            </div>
            <div className="col-4">
              <label className="form-label">skuName</label>
              <input className="form-control" value={q.skuName} onChange={(e) => set('skuName', e.target.value)} />
            </div>
            <div className="col-4">
              <label className="form-label">meterName</label>
              <input className="form-control" value={q.meterName} onChange={(e) => set('meterName', e.target.value)} />
            </div>
            <div className="col-4">
              <label className="form-label">meterName contains</label>
              <input className="form-control" value={q.contains} onChange={(e) => set('contains', e.target.value)} />
            </div>
            <div className="col-4 flex items-end gap-2">
              <button className="btn btn-primary" type="button" disabled={busy} onClick={run}>
                {busy ? 'Searching…' : 'Search'}
              </button>
              <button
                className="btn"
                type="button"
                onClick={() => setQ({ ...EMPTY, serviceName: '', region: '', armSkuName: '' })}
              >
                Clear
              </button>
            </div>
          </div>
          <label className="form-check mt-2">
            <input
              className="form-check-input"
              type="checkbox"
              checked={hideSpot}
              onChange={(e) => setHideSpot(e.target.checked)}
            />
            <span className="form-check-label">Hide Spot and Low Priority rows</span>
          </label>
          {msg && <div className="text-muted small mt-2">{msg}</div>}
        </div>
      </div>
      {shown.length > 0 && (
        <div className="card">
          <div className="table-responsive">
            <table className="table table-sm table-vcenter card-table">
              <thead>
                <tr>
                  <th>Product</th>
                  <th>SKU</th>
                  <th>Meter</th>
                  <th>Region</th>
                  <th>Type</th>
                  <th className="text-end">Tier from</th>
                  <th className="text-end">Unit price</th>
                  <th>Unit</th>
                  <th>Primary</th>
                  <th>Effective</th>
                </tr>
              </thead>
              <tbody>
                {shown.map((r, i) => (
                  <tr key={`${r.meterId}-${i}`}>
                    <td className="small">{r.productName}</td>
                    <td className="small">{r.skuName}</td>
                    <td className="small">{r.meterName}</td>
                    <td className="small">{r.armRegionName}</td>
                    <td className="small">
                      {r.type}
                      {r.reservationTerm ? ` ${r.reservationTerm}` : ''}
                    </td>
                    <td className="text-end small">{r.tierMinimumUnits}</td>
                    <td className="text-end small">
                      {unitMoney(r.unitPrice)}
                      {r.type === 'Reservation' && <div className="text-muted">whole term</div>}
                      {r.savingsPlan?.map((s) => (
                        <div key={s.term} className="text-muted">
                          SP {s.term}: {unitMoney(s.unitPrice)}
                        </div>
                      ))}
                    </td>
                    <td className="small">{r.unitOfMeasure}</td>
                    <td className="small">{r.isPrimaryMeterRegion ? 'yes' : 'no'}</td>
                    <td className="small">{r.effectiveStartDate.slice(0, 10)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      )}
    </div>
  );
}
