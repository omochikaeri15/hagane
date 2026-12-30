self.onmessage = (event) => {
  const [glue, compiled] = event.data;
  const real = self.fetch;
  let served = false;
  self.onmessage = null;
  self.fetch = (input, init) => {
    if (typeof input !== "string") return real.call(self, input, init);
    const url = new URL(input, glue).href;
    if (served || !compiled || !url.endsWith(".wasm")) return real.call(self, url, init);
    served = true;
    return Promise.resolve(compiled);
  };
  import(glue).catch((reason) => setTimeout(() => { throw reason; }));
};
