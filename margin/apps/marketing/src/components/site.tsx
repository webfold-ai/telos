import Link from "next/link";

/** Margin mark: a bounded treasury (outer square) with rising realized-P&L bars. */
export function Mark() {
  return (
    <svg
      className="mark"
      viewBox="0 0 100 100"
      fill="none"
      aria-hidden="true"
    >
      <rect x="6" y="6" width="88" height="88" rx="10" stroke="currentColor" strokeWidth="6" />
      <rect x="24" y="58" width="12" height="18" fill="currentColor" opacity="0.45" />
      <rect x="44" y="44" width="12" height="32" fill="currentColor" opacity="0.7" />
      <rect x="64" y="26" width="12" height="50" fill="currentColor" />
    </svg>
  );
}

export function Header() {
  return (
    <header>
      <nav className="shell nav-inner">
        <Link className="brand" href="/" aria-label="Margin home">
          <Mark />
          <span>Margin</span>
        </Link>
        <div className="nav-links">
          <Link href="#loop">The Loop</Link>
          <Link href="#authority">Authority</Link>
          <Link href="#profit">Why Profit</Link>
          <Link href="#safety">Safety</Link>
        </div>
      </nav>
    </header>
  );
}

export function Footer() {
  return (
    <footer>
      <div className="shell footer-shell">
        <div className="footer-grid">
          <div>
            <p>
              The autonomous P&amp;L business operator. Earnings measured, not
              claimed.
            </p>
          </div>
          <FooterCol
            title="Product"
            links={[
              ["The Loop", "#loop"],
              ["Authority Stack", "#authority"],
              ["Safety", "#safety"],
            ]}
          />
          <FooterCol
            title="Experiment"
            links={[
              ["Controlled A/B", "#experiment"],
              ["P&L Dashboard", "#"],
            ]}
          />
          <FooterCol title="Project" links={[["Tameion Agents Hackathon", "#hackathon"], ["Evidence", "#evidence"], ["Audit", "#audit"]]} />
        </div>
        <div className="copyright">
          © 2026 Margin. Settles on Arc in USDC.
          <span>Every action has a receipt.</span>
        </div>
      </div>
    </footer>
  );
}

function FooterCol({
  title,
  links,
}: {
  title: string;
  links: [string, string][];
}) {
  return (
    <div className="footer-col">
      <h4>{title}</h4>
      {links.map(([label, href]) => (
        <Link key={label} href={href}>
          {label}
        </Link>
      ))}
    </div>
  );
}

export function Label({ children }: { children: React.ReactNode }) {
  return <p className="label">[{children}]</p>;
}

export function Page({ children }: { children: React.ReactNode }) {
  return (
    <div className="site" id="top">
      <Header />
      <main className="shell main">{children}</main>
      <Footer />
    </div>
  );
}
