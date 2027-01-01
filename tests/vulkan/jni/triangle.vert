#version 450
// the corners come from a buffer that the app writes through vkMapMemory
layout(location = 0) in vec2 at;
layout(location = 1) in vec3 c;
layout(location = 0) out vec3 colour;
void main() { gl_Position = vec4(at, 0.0, 1.0); colour = c; }
