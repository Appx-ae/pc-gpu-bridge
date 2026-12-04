// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
import React from "react";
import ReactDOM from "react-dom/client";
import { Panel } from "./Panel";
import "./styles.css";
import "./tokens.css";
import "./v2.css";
import { followLook } from "./lib/look";

followLook();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <Panel />
  </React.StrictMode>,
);
