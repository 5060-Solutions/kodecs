// Create one program and three textures per display. Reuse them across frames.
export function drawYuv(canvas) {
  const gl = canvas.getContext("webgl2");
  if (!gl) throw Error("WebGL2 required for the preview");
  const program = gl.createProgram();
  function shader(kind, source) {
    const s = gl.createShader(kind);
    gl.shaderSource(s, "#version 300 es\n" + source);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw Error(gl.getShaderInfoLog(s));
    gl.attachShader(program, s);
    gl.deleteShader(s);
  }
  shader(gl.VERTEX_SHADER, `
    out vec2 uv;
    void main() {
      vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
      uv = vec2(p.x, 1.0-p.y);
      gl_Position = vec4(p*2.0-1.0, 0.0, 1.0);
    }`);
  shader(gl.FRAGMENT_SHADER, `
    precision highp float;
    in vec2 uv;
    uniform sampler2D Y, U, V;
    uniform vec2 weights;
    uniform bool full;
    out vec4 color;
    void main() {
      float y = texture(Y,uv).r * 255.0;
      float u = texture(U,uv).r * 255.0 - 128.0;
      float v = texture(V,uv).r * 255.0 - 128.0;
      y = full ? y / 255.0 : (y-16.0)/219.0;
      float r = y + (2.0-2.0*weights.x) * v / (full ? 255.0 : 224.0);
      float b = y + (2.0-2.0*weights.y) * u / (full ? 255.0 : 224.0);
      float g = (y - weights.x*r - weights.y*b) / (1.0-weights.x-weights.y);
      color = vec4(r,g,b,1.0);
    }`);
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program,gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(program));
  gl.useProgram(program);
  gl.pixelStorei(gl.UNPACK_ALIGNMENT,1);
  canvas.dataset.renderer = "webgl2";
  for (const [i, name] of ["Y","U","V"].entries()) {
    gl.activeTexture(gl.TEXTURE0+i);
    gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
    for (const p of [gl.TEXTURE_MIN_FILTER,gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D,p,gl.LINEAR);
    for (const p of [gl.TEXTURE_WRAP_S,gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D,p,gl.CLAMP_TO_EDGE);
    gl.uniform1i(gl.getUniformLocation(program,name),i);
  }
  const full = gl.getUniformLocation(program,"full");
  const weights = gl.getUniformLocation(program,"weights");
  return ({width,height,pixels,matrix=1,fullRange=false}) => {
    if (width !== canvas.width || height !== canvas.height) {
      canvas.width = width; canvas.height = height;
      gl.viewport(0,0,width,height);
    }
    gl.uniform1i(full,fullRange);
    // H.264 Table E-5. Use BT.709 for unspecified HD, BT.601 for SD.
    const coefficients = {1:[.2126,.0722], 4:[.30,.11], 5:[.299,.114], 6:[.299,.114], 7:[.212,.087], 9:[.2627,.0593]};
    gl.uniform2fv(weights,coefficients[matrix] ?? coefficients[height > 576 ? 1 : 6]);
    const n = width*height;
    for (const [i,offset] of [0,n,n+n/4].entries()) {
      const scale = i ? 2 : 1;
      gl.activeTexture(gl.TEXTURE0+i);
      gl.texImage2D(gl.TEXTURE_2D,0,gl.R8,width/scale,height/scale,0,gl.RED,gl.UNSIGNED_BYTE,pixels.subarray(offset));
    }
    gl.drawArrays(gl.TRIANGLES,0,3);
    if (gl.getError() !== gl.NO_ERROR) throw Error("WebGL2 could not draw this frame");
  };
}
