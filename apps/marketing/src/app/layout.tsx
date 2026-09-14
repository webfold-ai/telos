import type { Metadata } from "next";
import "./globals.css";
import "./anchor-reset.css";

export const metadata: Metadata = {
  title: "Margin — the Autonomous P&L Business Operator",
  description:
    "An autonomous CFO/COO with a bounded testnet-USDC treasury that must earn the right to keep spending by producing verified profit. Objective function: realized, attributable operating profit — not completed tasks.",
};

export default function RootLayout({
  children,
}: Readonly<{
  children: React.ReactNode;
}>) {
  return (
    <html lang="en" className="h-full antialiased">
      <body className="min-h-full flex flex-col">{children}</body>
    </html>
  );
}
