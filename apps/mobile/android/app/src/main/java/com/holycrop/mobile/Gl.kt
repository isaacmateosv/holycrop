package com.holycrop.mobile

import android.graphics.RectF
import android.graphics.SurfaceTexture
import android.opengl.EGL14
import android.opengl.EGLConfig
import android.opengl.EGLExt
import android.opengl.EGLSurface
import android.opengl.GLES11Ext
import android.opengl.GLES30
import android.view.Surface
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.cos
import kotlin.math.sin

/** An OpenGL context for one thread. Create, use and release it on that thread. */
class GlContext {
    private val display = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
    private val config: EGLConfig
    private val context: android.opengl.EGLContext
    private val offscreen: EGLSurface

    init {
        val version = IntArray(2)
        check(EGL14.eglInitialize(display, version, 0, version, 1)) { "no OpenGL display" }
        val wanted = intArrayOf(
            EGL14.EGL_RED_SIZE, 8, EGL14.EGL_GREEN_SIZE, 8, EGL14.EGL_BLUE_SIZE, 8, EGL14.EGL_ALPHA_SIZE, 8,
            EGL14.EGL_RENDERABLE_TYPE, EGLExt.EGL_OPENGL_ES3_BIT_KHR,
            EGL14.EGL_SURFACE_TYPE, EGL14.EGL_WINDOW_BIT or EGL14.EGL_PBUFFER_BIT,
            EGLExt.EGL_RECORDABLE_ANDROID, 1, EGL14.EGL_NONE,
        )
        val configs = arrayOfNulls<EGLConfig>(1)
        EGL14.eglChooseConfig(display, wanted, 0, configs, 0, 1, IntArray(1), 0)
        config = checkNotNull(configs[0]) { "no OpenGL configuration can record video" }
        context = EGL14.eglCreateContext(
            display, config, EGL14.EGL_NO_CONTEXT,
            intArrayOf(EGL14.EGL_CONTEXT_CLIENT_VERSION, 3, EGL14.EGL_NONE), 0,
        )
        check(context != EGL14.EGL_NO_CONTEXT) { "no OpenGL ES 3 context" }
        offscreen = EGL14.eglCreatePbufferSurface(
            display, config, intArrayOf(EGL14.EGL_WIDTH, 1, EGL14.EGL_HEIGHT, 1, EGL14.EGL_NONE), 0,
        )
        makeCurrent(offscreen)
    }

    private fun makeCurrent(surface: EGLSurface) = EGL14.eglMakeCurrent(display, surface, surface, context)

    /** A screen or an encoder to draw on. */
    inner class Target(surface: Surface, var width: Int, var height: Int) {
        private val egl = EGL14.eglCreateWindowSurface(
            display, config, surface, intArrayOf(EGL14.EGL_NONE), 0,
        )

        /** Draws and presents a picture; false when the surface is gone. */
        fun draw(timeNs: Long? = null, content: () -> Unit): Boolean {
            if (egl == EGL14.EGL_NO_SURFACE || !makeCurrent(egl)) return false
            // Never wait for the screen: two previews would halve the frame rate.
            EGL14.eglSwapInterval(display, 0)
            GLES30.glBindFramebuffer(GLES30.GL_FRAMEBUFFER, 0)
            GLES30.glViewport(0, 0, width, height)
            content()
            timeNs?.let { EGLExt.eglPresentationTimeANDROID(display, egl, it) }
            val shown = EGL14.eglSwapBuffers(display, egl)
            makeCurrent(offscreen)
            return shown
        }

        fun release() {
            makeCurrent(offscreen)
            if (egl != EGL14.EGL_NO_SURFACE) EGL14.eglDestroySurface(display, egl)
        }
    }

    fun release() {
        EGL14.eglMakeCurrent(display, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT)
        EGL14.eglDestroySurface(display, offscreen)
        EGL14.eglDestroyContext(display, context)
        EGL14.eglReleaseThread()
    }
}

/** How a source's buffers map to an upright picture. */
data class Orientation(val width: Int, val height: Int, val clockwise: Int = 0, val mirrored: Boolean = false)

/**
 * Receives pictures from the camera or a decoder, turns them upright into the *canvas*, and draws
 * the canvas or parts of it elsewhere. Everything runs on the thread that owns the [GlContext].
 */
class Canvas {
    private val external = texture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES30.GL_LINEAR)
    val input = SurfaceTexture(external)

    private val upright = Program(
        """
        uniform mat4 uTexture;
        uniform vec2 uTurn;
        uniform float uMirror;
        void main() {
            vec2 c = aUv - 0.5;
            vec2 st = vec2(uTurn.x * c.x - uTurn.y * c.y, uTurn.y * c.x + uTurn.x * c.y) + 0.5;
            st.x = mix(st.x, 1.0 - st.x, uMirror);
            vUv = (uTexture * vec4(st, 0.0, 1.0)).xy;
            gl_Position = vec4(aUv * 2.0 - 1.0, 0.0, 1.0);
        }
        """,
        "samplerExternalOES", "#extension GL_OES_EGL_image_external_essl3 : require\n",
    )
    private val part = Program(
        """
        uniform vec4 uPart; // left, bottom, width, height in texture coordinates
        void main() {
            vUv = uPart.xy + aUv * uPart.zw;
            gl_Position = vec4(aUv * 2.0 - 1.0, 0.0, 1.0);
        }
        """,
        "sampler2D", "",
    )
    private val matrix = FloatArray(16)
    private var picture = 0
    private var pictureBuffer = 0
    private var small = 0
    private var smallBuffer = 0
    private var smallWidth = 0
    private var smallHeight = 0
    private var pixels = ByteBuffer.allocateDirect(0)

    var width = 0
        private set
    var height = 0
        private set

    /** Takes the newest picture and turns it upright. Returns its time in nanoseconds. */
    fun update(o: Orientation): Long {
        input.updateTexImage()
        input.getTransformMatrix(matrix)
        val sideways = o.clockwise % 180 != 0
        resize(if (sideways) o.height else o.width, if (sideways) o.width else o.height)
        GLES30.glBindFramebuffer(GLES30.GL_FRAMEBUFFER, pictureBuffer)
        GLES30.glViewport(0, 0, width, height)
        upright.use(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, external)
        GLES30.glUniformMatrix4fv(upright.uniform("uTexture"), 1, false, matrix, 0)
        val angle = Math.toRadians(o.clockwise.toDouble())
        GLES30.glUniform2f(upright.uniform("uTurn"), cos(angle).toFloat(), sin(angle).toFloat())
        GLES30.glUniform1f(upright.uniform("uMirror"), if (o.mirrored) 1f else 0f)
        GLES30.glDrawArrays(GLES30.GL_TRIANGLE_STRIP, 0, 4)
        return input.timestamp
    }

    /** Draws a part of the canvas (0..1 from the top left) over the whole current target. */
    fun draw(crop: RectF) {
        part.use(GLES30.GL_TEXTURE_2D, picture)
        GLES30.glUniform4f(part.uniform("uPart"), crop.left, 1 - crop.bottom, crop.width(), crop.height())
        GLES30.glDrawArrays(GLES30.GL_TRIANGLE_STRIP, 0, 4)
    }

    /** The whole canvas scaled down, as RGBA rows from the top. Reused by the next call. */
    fun readSmall(w: Int, h: Int): ByteBuffer {
        if (w != smallWidth || h != smallHeight) {
            GLES30.glDeleteTextures(1, intArrayOf(small), 0)
            GLES30.glDeleteFramebuffers(1, intArrayOf(smallBuffer), 0)
            small = image(w, h)
            smallBuffer = framebuffer(small)
            smallWidth = w
            smallHeight = h
            pixels = ByteBuffer.allocateDirect(w * h * 4).order(ByteOrder.nativeOrder())
        }
        // Averages neighbours, so thin details do not flicker in the small copy.
        GLES30.glBindTexture(GLES30.GL_TEXTURE_2D, picture)
        GLES30.glGenerateMipmap(GLES30.GL_TEXTURE_2D)
        GLES30.glBindFramebuffer(GLES30.GL_FRAMEBUFFER, smallBuffer)
        GLES30.glViewport(0, 0, w, h)
        part.use(GLES30.GL_TEXTURE_2D, picture)
        GLES30.glTexParameteri(GLES30.GL_TEXTURE_2D, GLES30.GL_TEXTURE_MIN_FILTER, GLES30.GL_LINEAR_MIPMAP_LINEAR)
        // glReadPixels starts at the bottom row, so draw upside down.
        GLES30.glUniform4f(part.uniform("uPart"), 0f, 1f, 1f, -1f)
        GLES30.glDrawArrays(GLES30.GL_TRIANGLE_STRIP, 0, 4)
        GLES30.glTexParameteri(GLES30.GL_TEXTURE_2D, GLES30.GL_TEXTURE_MIN_FILTER, GLES30.GL_LINEAR)
        pixels.clear()
        GLES30.glReadPixels(0, 0, w, h, GLES30.GL_RGBA, GLES30.GL_UNSIGNED_BYTE, pixels)
        return pixels
    }

    fun release() {
        input.release()
    }

    private fun resize(w: Int, h: Int) {
        if (w == width && h == height) return
        GLES30.glDeleteTextures(1, intArrayOf(picture), 0)
        GLES30.glDeleteFramebuffers(1, intArrayOf(pictureBuffer), 0)
        picture = image(w, h)
        pictureBuffer = framebuffer(picture)
        width = w
        height = h
    }

    private fun image(w: Int, h: Int): Int {
        val id = texture(GLES30.GL_TEXTURE_2D, GLES30.GL_LINEAR)
        GLES30.glTexImage2D(
            GLES30.GL_TEXTURE_2D, 0, GLES30.GL_RGBA8, w, h, 0, GLES30.GL_RGBA, GLES30.GL_UNSIGNED_BYTE, null,
        )
        return id
    }

    private fun framebuffer(texture: Int): Int {
        val id = IntArray(1)
        GLES30.glGenFramebuffers(1, id, 0)
        GLES30.glBindFramebuffer(GLES30.GL_FRAMEBUFFER, id[0])
        GLES30.glFramebufferTexture2D(
            GLES30.GL_FRAMEBUFFER, GLES30.GL_COLOR_ATTACHMENT0, GLES30.GL_TEXTURE_2D, texture, 0,
        )
        return id[0]
    }

    private fun texture(target: Int, filter: Int): Int {
        val id = IntArray(1)
        GLES30.glGenTextures(1, id, 0)
        GLES30.glBindTexture(target, id[0])
        GLES30.glTexParameteri(target, GLES30.GL_TEXTURE_MIN_FILTER, filter)
        GLES30.glTexParameteri(target, GLES30.GL_TEXTURE_MAG_FILTER, filter)
        GLES30.glTexParameteri(target, GLES30.GL_TEXTURE_WRAP_S, GLES30.GL_CLAMP_TO_EDGE)
        GLES30.glTexParameteri(target, GLES30.GL_TEXTURE_WRAP_T, GLES30.GL_CLAMP_TO_EDGE)
        return id[0]
    }
}

/** Draws a rectangle whose corners are the vertex numbers 0..3; `aUv` runs from 0 to 1. */
private class Program(vertex: String, sampler: String, extension: String) {
    private val id = GLES30.glCreateProgram()

    init {
        val corner = "#define aUv vec2(float(gl_VertexID & 1), float(gl_VertexID >> 1))\n"
        attach(GLES30.GL_VERTEX_SHADER, "#version 300 es\n${corner}out vec2 vUv;\n$vertex")
        attach(
            GLES30.GL_FRAGMENT_SHADER,
            "#version 300 es\n${extension}precision mediump float;\nin highp vec2 vUv;\n" +
                "uniform $sampler uImage;\nout vec4 color;\n" +
                "void main() { color = vec4(texture(uImage, vUv).rgb, 1.0); }",
        )
        GLES30.glLinkProgram(id)
        val linked = IntArray(1)
        GLES30.glGetProgramiv(id, GLES30.GL_LINK_STATUS, linked, 0)
        check(linked[0] != 0) { "OpenGL: ${GLES30.glGetProgramInfoLog(id)}" }
    }

    private fun attach(type: Int, source: String) {
        val shader = GLES30.glCreateShader(type)
        GLES30.glShaderSource(shader, source)
        GLES30.glCompileShader(shader)
        GLES30.glAttachShader(id, shader)
        val log = GLES30.glGetShaderInfoLog(shader)
        if (log.isNotBlank()) android.util.Log.w("HolyCrop", log)
    }

    fun uniform(name: String) = GLES30.glGetUniformLocation(id, name)

    fun use(target: Int, texture: Int) {
        GLES30.glUseProgram(id)
        GLES30.glActiveTexture(GLES30.GL_TEXTURE0)
        GLES30.glBindTexture(target, texture)
        GLES30.glUniform1i(uniform("uImage"), 0)
    }
}
